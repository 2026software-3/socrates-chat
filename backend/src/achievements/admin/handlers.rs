use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use sqlx::{Postgres, Transaction};

use super::{
    AchievementPatch, AchievementResult, AchievementView, CONDITION_TYPES, DEFAULT_POINTS,
    LevelPatch, Localized, MAX_DESCRIPTION_CHARS, MAX_LEVELS, MAX_NAME_CHARS, NewAchievement,
    NewLevel, NewText, Row, Translation, checked_points, checked_threshold, clean_text, fold, load,
    select_rows, takes_no_parameter,
    translation::{TranslationTask, spawn_translation, validate_translation},
    valid_id,
};
use crate::{
    AppState, achievements,
    audit::{self, AuditAction, AuditEntry},
    auth::RequireAdmin,
    error::ApiError,
};

struct InitialTexts {
    name: Localized,
    description: Localized,
    pending_languages: Vec<String>,
    deferred: Option<(String, String, String)>,
}

fn parse_levels(
    condition_type: &str,
    levels: Option<Vec<NewLevel>>,
    threshold: Option<i64>,
    points: Option<i64>,
) -> Result<Vec<(i32, i32)>, ApiError> {
    let parsed = if let Some(levels) = levels {
        if levels.is_empty() || threshold.is_some() || points.is_some() {
            return Err(ApiError::bad_request(
                "invalid_request",
                "等級不可為空，也不可與單級欄位同時提供",
            ));
        }
        if levels.len() > MAX_LEVELS {
            return Err(ApiError::bad_request(
                "too_many_levels",
                "一個成就最多 10 級",
            ));
        }
        levels
            .into_iter()
            .map(|level| {
                Ok((
                    checked_threshold(condition_type, level.threshold)?,
                    checked_points(level.points.unwrap_or(DEFAULT_POINTS))?,
                ))
            })
            .collect::<Result<Vec<_>, ApiError>>()?
    } else {
        let threshold = match threshold {
            Some(v) => checked_threshold(condition_type, v)?,
            None if takes_no_parameter(condition_type) => 1,
            None => return Err(ApiError::bad_request("invalid_threshold", "請提供門檻")),
        };
        vec![(threshold, checked_points(points.unwrap_or(DEFAULT_POINTS))?)]
    };
    if parsed.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
        return Err(ApiError::bad_request(
            "thresholds_not_increasing",
            "同一成就各級門檻必須嚴格遞增",
        ));
    }
    Ok(parsed)
}

fn resolve_initial_texts(
    name: NewText,
    description: NewText,
    source_language: Option<&str>,
    browser_translations: &BTreeMap<String, Translation>,
) -> Result<InitialTexts, ApiError> {
    match (name, description, source_language) {
        (NewText::Localized(name), NewText::Localized(description), None)
            if browser_translations.is_empty() =>
        {
            Ok(InitialTexts {
                name: Localized {
                    zh_tw: clean_text(&name.zh_tw, MAX_NAME_CHARS, "invalid_name")?,
                    en: clean_text(&name.en, MAX_NAME_CHARS, "invalid_name")?,
                    es: clean_text(&name.es, MAX_NAME_CHARS, "invalid_name")?,
                },
                description: Localized {
                    zh_tw: clean_text(
                        &description.zh_tw,
                        MAX_DESCRIPTION_CHARS,
                        "invalid_description",
                    )?,
                    en: clean_text(
                        &description.en,
                        MAX_DESCRIPTION_CHARS,
                        "invalid_description",
                    )?,
                    es: clean_text(
                        &description.es,
                        MAX_DESCRIPTION_CHARS,
                        "invalid_description",
                    )?,
                },
                pending_languages: Vec::new(),
                deferred: None,
            })
        }
        (NewText::Single(name), NewText::Single(description), Some(source))
            if ["zh-TW", "en", "es"].contains(&source) =>
        {
            let name = clean_text(&name, MAX_NAME_CHARS, "invalid_name")?;
            let description =
                clean_text(&description, MAX_DESCRIPTION_CHARS, "invalid_description")?;
            if browser_translations.keys().any(|language| {
                language == source || !["zh-TW", "en", "es"].contains(&language.as_str())
            }) {
                return Err(ApiError::bad_request(
                    "invalid_request",
                    "瀏覽器譯文必須使用其他支援的語言",
                ));
            }
            let mut pending = Vec::new();
            let texts: Vec<_> = ["zh-TW", "en", "es"]
                .into_iter()
                .map(|language| {
                    if language == source {
                        return (name.clone(), description.clone());
                    }
                    let browser = browser_translations.get(language).and_then(|text| {
                        validate_translation(&name, &description, &text.name, &text.description)
                    });
                    browser.unwrap_or_else(|| {
                        pending.push(language.to_owned());
                        (name.clone(), description.clone())
                    })
                })
                .collect();
            let mut texts = texts.into_iter();
            let (zh_name, zh_desc) = texts.next().expect("texts has one entry per language");
            let (en_name, en_desc) = texts.next().expect("texts has one entry per language");
            let (es_name, es_desc) = texts.next().expect("texts has one entry per language");
            Ok(InitialTexts {
                name: Localized {
                    zh_tw: zh_name,
                    en: en_name,
                    es: es_name,
                },
                description: Localized {
                    zh_tw: zh_desc,
                    en: en_desc,
                    es: es_desc,
                },
                pending_languages: pending,
                deferred: Some((source.to_owned(), name, description)),
            })
        }
        _ => Err(ApiError::bad_request(
            "invalid_request",
            "請提供來源語言與單語名稱、說明",
        )),
    }
}

struct PatchedTexts {
    name_zh_tw: Option<String>,
    name_en: Option<String>,
    name_es: Option<String>,
    desc_zh_tw: Option<String>,
    desc_en: Option<String>,
    desc_es: Option<String>,
    completed_languages: Vec<&'static str>,
}

fn parse_text_patch(b: &AchievementPatch) -> Result<PatchedTexts, ApiError> {
    let text =
        |t: &Option<String>, max, code| t.as_deref().map(|t| clean_text(t, max, code)).transpose();
    let (name, description) = (b.name.as_ref(), b.description.as_ref());
    let name_zh_tw = name.map_or(Ok(None), |n| text(&n.zh_tw, MAX_NAME_CHARS, "invalid_name"))?;
    let name_en = name.map_or(Ok(None), |n| text(&n.en, MAX_NAME_CHARS, "invalid_name"))?;
    let name_es = name.map_or(Ok(None), |n| text(&n.es, MAX_NAME_CHARS, "invalid_name"))?;
    let desc_zh_tw = description.map_or(Ok(None), |n| {
        text(&n.zh_tw, MAX_DESCRIPTION_CHARS, "invalid_description")
    })?;
    let desc_en = description.map_or(Ok(None), |n| {
        text(&n.en, MAX_DESCRIPTION_CHARS, "invalid_description")
    })?;
    let desc_es = description.map_or(Ok(None), |n| {
        text(&n.es, MAX_DESCRIPTION_CHARS, "invalid_description")
    })?;
    let completed_languages = [
        ("zh-TW", name_zh_tw.is_some() && desc_zh_tw.is_some()),
        ("en", name_en.is_some() && desc_en.is_some()),
        ("es", name_es.is_some() && desc_es.is_some()),
    ]
    .into_iter()
    .filter_map(|(language, complete)| complete.then_some(language))
    .collect();
    Ok(PatchedTexts {
        name_zh_tw,
        name_en,
        name_es,
        desc_zh_tw,
        desc_en,
        desc_es,
        completed_languages,
    })
}

fn sync_pending_text_patches(
    before: &AchievementView,
    patched: &mut PatchedTexts,
) -> Result<(), ApiError> {
    for (language, name, description) in [
        ("zh-TW", &patched.name_zh_tw, &patched.desc_zh_tw),
        ("en", &patched.name_en, &patched.desc_en),
        ("es", &patched.name_es, &patched.desc_es),
    ] {
        if before
            .pending_languages
            .iter()
            .any(|pending| pending == language)
            && name.is_some() != description.is_some()
        {
            return Err(ApiError::bad_request(
                "invalid_request",
                "請同時提供待翻譯語言的名稱與說明",
            ));
        }
    }
    let (source_name, source_description) = match before.source_language.as_deref() {
        Some("zh-TW") => (patched.name_zh_tw.clone(), patched.desc_zh_tw.clone()),
        Some("en") => (patched.name_en.clone(), patched.desc_en.clone()),
        Some("es") => (patched.name_es.clone(), patched.desc_es.clone()),
        _ => (None, None),
    };
    for (language, name, description) in [
        ("zh-TW", &mut patched.name_zh_tw, &mut patched.desc_zh_tw),
        ("en", &mut patched.name_en, &mut patched.desc_en),
        ("es", &mut patched.name_es, &mut patched.desc_es),
    ] {
        if before
            .pending_languages
            .iter()
            .any(|pending| pending == language)
            && !patched.completed_languages.contains(&language)
        {
            *name = source_name.clone();
            *description = source_description.clone();
        }
    }
    Ok(())
}

async fn apply_level_patches(
    tx: &mut Transaction<'_, Postgres>,
    id: &str,
    before: &AchievementView,
    levels: Option<&[LevelPatch]>,
) -> Result<bool, ApiError> {
    let mut lowered = false;
    let mut seen = Vec::new();
    for l in levels.into_iter().flatten() {
        let current = before
            .levels
            .iter()
            .find(|c| c.level == l.level)
            .ok_or(ApiError::bad_request("unknown_level", "沒有這個等級"))?;
        if seen.contains(&l.level) {
            return Err(ApiError::bad_request("unknown_level", "等級重複"));
        }
        seen.push(l.level);
        let threshold = l
            .threshold
            .map(|v| checked_threshold(&before.condition_type, v))
            .transpose()?;
        let points = l.points.map(checked_points).transpose()?;
        lowered |= threshold.is_some_and(|t| t < current.threshold);
        sqlx::query(
            "UPDATE achievements SET threshold = COALESCE($3, threshold), points = COALESCE($4, points)
             WHERE id = $1 AND level = $2",
        )
        .bind(id)
        .bind(l.level)
        .bind(threshold)
        .bind(points)
        .execute(&mut **tx)
        .await?;
    }
    Ok(lowered)
}

/// 管理者查看所有成就（含停用者）。
#[utoipa::path(
    get,
    path = "/api/admin/achievements",
    tag = "achievements",
    summary = "成就清單（管理者）",
    responses((status = 200, description = "所有成就與各級門檻、點數", body = [AchievementView]))
)]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<Vec<AchievementView>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(select_rows!("ORDER BY id, level"))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(fold(rows)))
}

/// 管理者新增成就：限內建條件型別，支援多級與單語翻譯。
#[utoipa::path(
    post,
    path = "/api/admin/achievements",
    tag = "achievements",
    summary = "新增成就（管理者）",
    request_body = NewAchievement,
    responses(
        (status = 201, description = "已建立；已達成條件的學生立即解鎖並入帳", body = AchievementResult),
        (status = 400, description = "invalid_request、too_many_levels、invalid_id、invalid_condition_type、invalid_threshold、invalid_points、invalid_name、invalid_description", body = crate::error::ErrorBody),
        (status = 409, description = "achievement_exists", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn create(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    body: Result<Json<NewAchievement>, JsonRejection>,
) -> Result<(StatusCode, Json<AchievementResult>), ApiError> {
    let Json(b) = body.map_err(ApiError::invalid_request_body)?;
    if !valid_id(&b.id) {
        return Err(ApiError::bad_request(
            "invalid_id",
            "識別碼需以小寫英文字母開頭，只含小寫英文字母、數字與底線，最長 64 字元",
        ));
    }
    if !CONDITION_TYPES.contains(&b.condition_type.as_str()) {
        return Err(ApiError::bad_request(
            "invalid_condition_type",
            "條件型別必須是內建型別",
        ));
    }
    let levels = parse_levels(&b.condition_type, b.levels, b.threshold, b.points)?;
    let texts = resolve_initial_texts(
        b.name,
        b.description,
        b.source_language.as_deref(),
        &b.browser_translations,
    )?;

    let mut tx = state.pool.begin().await?;
    achievements::lock_catalog_for_update(&mut tx).await?;
    let sort_order = match b.sort_order {
        Some(v) => v,
        None => {
            sqlx::query_scalar("SELECT COALESCE(max(sort_order), 0) + 1 FROM achievements")
                .fetch_one(&mut *tx)
                .await?
        }
    };
    for (index, (threshold, points)) in levels.into_iter().enumerate() {
        let level = i32::try_from(index + 1)
            .map_err(|_| ApiError::bad_request("invalid_request", "等級數量過多"))?;
        let inserted = sqlx::query(
            "INSERT INTO achievements
                (id, level, condition_type, threshold, points, name_zh_tw, name_en, name_es,
                 description_zh_tw, description_en, description_es, sort_order, pending_languages, source_language)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
             ON CONFLICT DO NOTHING",
        )
        .bind(&b.id)
        .bind(level)
        .bind(&b.condition_type)
        .bind(threshold)
        .bind(points)
        .bind(&texts.name.zh_tw)
        .bind(&texts.name.en)
        .bind(&texts.name.es)
        .bind(&texts.description.zh_tw)
        .bind(&texts.description.en)
        .bind(&texts.description.es)
        .bind(sort_order)
        .bind(&texts.pending_languages)
        .bind(&b.source_language)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Err(ApiError::conflict(
                "achievement_exists",
                "已有相同識別碼的成就",
            ));
        }
    }
    let unlocked = achievements::backfill_in_tx(&mut tx, &b.id).await?.len() as i64;
    let view = load(&mut tx, &b.id, false)
        .await?
        .ok_or(ApiError::internal())?;
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::AchievementCreated, &b.id)
            .item_count(unlocked)
            .values(None, &view),
    )
    .await?;
    tx.commit().await?;
    let job_id = match texts.deferred {
        Some((source, name, description)) if !texts.pending_languages.is_empty() => {
            spawn_translation(
                &state,
                cu.user.id,
                TranslationTask {
                    id: b.id.clone(),
                    source,
                    name,
                    description,
                    languages: texts.pending_languages,
                },
            )
            .await?
        }
        _ => None,
    };
    Ok((
        StatusCode::CREATED,
        Json(AchievementResult {
            achievement: view,
            retroactive_unlocks: unlocked,
            job_id,
        }),
    ))
}

/// 管理者修改成就：文字、啟用狀態、排序與各級門檻、點數。條件型別不可改，也沒有刪除。
#[utoipa::path(
    patch,
    path = "/api/admin/achievements/{id}",
    tag = "achievements",
    summary = "修改成就（管理者）",
    params(("id" = String, Path, description = "成就識別碼")),
    request_body = AchievementPatch,
    responses(
        (status = 200, description = "已更新；降低門檻或重新啟用時，已達成條件的學生立即解鎖並入帳", body = AchievementResult),
        (status = 400, description = "invalid_request、empty_update、unknown_level、invalid_threshold、invalid_points、invalid_name、invalid_description、thresholds_not_increasing", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn update(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Result<Json<AchievementPatch>, JsonRejection>,
) -> Result<Json<AchievementResult>, ApiError> {
    let Json(b) = body.map_err(ApiError::invalid_request_body)?;
    if b.name.is_none()
        && b.description.is_none()
        && b.enabled.is_none()
        && b.sort_order.is_none()
        && b.levels.is_none()
    {
        return Err(ApiError::bad_request("empty_update", "沒有要修改的內容"));
    }
    let mut patched = parse_text_patch(&b)?;
    let mut tx = state.pool.begin().await?;
    achievements::lock_catalog_for_update(&mut tx).await?;
    let before = load(&mut tx, &id, true)
        .await?
        .ok_or(ApiError::not_found())?;

    sync_pending_text_patches(&before, &mut patched)?;
    let lowered = apply_level_patches(&mut tx, &id, &before, b.levels.as_deref()).await?;

    sqlx::query(
        "UPDATE achievements SET
            name_zh_tw = COALESCE($2, name_zh_tw), name_en = COALESCE($3, name_en),
            name_es = COALESCE($4, name_es), description_zh_tw = COALESCE($5, description_zh_tw),
            description_en = COALESCE($6, description_en), description_es = COALESCE($7, description_es),
            enabled = COALESCE($8, enabled), sort_order = COALESCE($9, sort_order),
            pending_languages = ARRAY(SELECT unnest(pending_languages) EXCEPT SELECT unnest($10::text[]))
         WHERE id = $1",
    )
    .bind(&id)
    .bind(patched.name_zh_tw)
    .bind(patched.name_en)
    .bind(patched.name_es)
    .bind(patched.desc_zh_tw)
    .bind(patched.desc_en)
    .bind(patched.desc_es)
    .bind(b.enabled)
    .bind(b.sort_order)
    .bind(&patched.completed_languages)
    .execute(&mut *tx)
    .await?;

    let after = load(&mut tx, &id, false)
        .await?
        .ok_or(ApiError::internal())?;
    if after
        .levels
        .windows(2)
        .any(|w| w[0].threshold >= w[1].threshold)
    {
        return Err(ApiError::bad_request(
            "thresholds_not_increasing",
            "同一成就各級門檻必須嚴格遞增",
        ));
    }
    let reenabled = !before.enabled && after.enabled;
    let unlocked = if lowered || reenabled {
        achievements::backfill_in_tx(&mut tx, &id).await?.len() as i64
    } else {
        0
    };
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::AchievementUpdated, &id)
            .item_count(unlocked)
            .values(Some(&before), &after),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(AchievementResult {
        achievement: after,
        retroactive_unlocks: unlocked,
        job_id: None,
    }))
}

//! 稽核日誌只記操作者、動作與公告編號，不記公告內文。

mod maintenance;
mod translation;

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::RequireAdmin,
    catalog::nullable,
    error::ApiError,
    input_text::{Lines, TRANSLATION_FACTOR, clean},
    pagination::DbTime,
};

pub(crate) use maintenance::{
    __path_get_maintenance, __path_set_maintenance, blocks_login, get_maintenance, set_maintenance,
};
pub use maintenance::{MAINTENANCE_ERROR, MaintenanceFlag};
#[doc(hidden)]
pub use translation::RetryGuard;
pub use translation::{
    RetryJobs, resume_pending_translations, retry_pending_translation, schedule_retry,
};
use translation::{TRANSLATED, translate_pair};

const KINDS: [&str; 2] = ["general", "downtime"];
const MAX_TEXT_CHARS: usize = 300;
/// en、es 譯文的上限：機器譯文與管理者手動修正共用，避免長公告的機器譯文改一個字就被拒（#528）。
const MAX_TRANSLATION_CHARS: usize = MAX_TEXT_CHARS * TRANSLATION_FACTOR;

/// 文字欄位的字數上限，與超過時回給前端的訊息（訊息裡寫的字數要等於 `max_chars`）。
#[derive(Clone, Copy)]
struct TextLimit {
    max_chars: usize,
    message: &'static str,
}

const TEXT_LIMIT: TextLimit = TextLimit {
    max_chars: MAX_TEXT_CHARS,
    message: "公告內文不得為空、不可含控制字元 NUL，且最多 300 字",
};
const TRANSLATION_LIMIT: TextLimit = TextLimit {
    max_chars: MAX_TRANSLATION_CHARS,
    message: "公告譯文不得為空、不可含控制字元 NUL，且最多 600 字",
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/announcements", get(public_list))
        .route("/api/admin/announcements", get(list).post(create))
        .route(
            "/api/admin/announcements/{id}",
            axum::routing::patch(update).delete(remove),
        )
        .route(
            "/api/admin/announcements/{id}/retranslate",
            axum::routing::post(retranslate),
        )
        .route(
            "/api/admin/maintenance",
            get(get_maintenance).put(set_maintenance),
        )
}

#[derive(Serialize, FromRow, utoipa::ToSchema)]
pub(crate) struct AnnouncementView {
    id: Uuid,
    /// `general` 一般、`downtime` 停機預告
    kind: String,
    text_zh_tw: String,
    /// 尚未翻譯時為 null（列在 `pending_languages`）
    text_en: Option<String>,
    text_es: Option<String>,
    /// 尚待翻譯完成的語言（`en`、`es`）
    pending_languages: Vec<String>,
    starts_at: DateTime<Utc>,
    /// null 表示到管理者停用或刪除為止
    ends_at: Option<DateTime<Utc>>,
    enabled: bool,
}

/// 公告檢視的欄位；用巨集讓 SQL 在編譯期拼成靜態字串（sqlx 不收執行期組出來的 SQL）。
macro_rules! view_columns {
    () => {
        "id, kind, text_zh_tw, text_en, text_es, pending_languages, starts_at, ends_at, enabled"
    };
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewAnnouncement {
    /// `general` 或 `downtime`
    kind: String,
    /// zh-TW 內文（必填，最多 300 字）；en、es 由系統翻譯
    #[schema(max_length = 300)]
    text_zh_tw: String,
    /// 預設為建立當下
    starts_at: Option<DateTime<Utc>>,
    /// 不填表示到管理者停用或刪除為止
    ends_at: Option<DateTime<Utc>>,
    /// 預設啟用
    enabled: Option<bool>,
}

/// 沒帶＝保留；`ends_at` 的 `null`＝清除。
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnnouncementPatch {
    kind: Option<String>,
    /// 內文改變時會重新翻譯，並覆蓋 en、es 的譯文（同次請求手動給的譯文優先）
    #[schema(max_length = 300)]
    text_zh_tw: Option<String>,
    /// 手動修改譯文
    #[schema(max_length = 600)]
    text_en: Option<String>,
    #[schema(max_length = 600)]
    text_es: Option<String>,
    starts_at: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<DateTime<Utc>>)]
    ends_at: Option<Option<DateTime<Utc>>>,
    enabled: Option<bool>,
}

#[derive(FromRow)]
struct PublicRow {
    id: Uuid,
    kind: String,
    text_zh_tw: String,
    text_en: Option<String>,
    text_es: Option<String>,
}

enum TranslationUpdate {
    Keep,
    Clear,
    Set(String),
}

impl TranslationUpdate {
    fn touches(&self) -> bool {
        !matches!(self, Self::Keep)
    }

    fn into_text(self) -> Option<String> {
        match self {
            Self::Set(text) => Some(text),
            Self::Keep | Self::Clear => None,
        }
    }
}

struct ResolvedTranslations {
    en: TranslationUpdate,
    es: TranslationUpdate,
    touched: Vec<String>,
    failed: Vec<String>,
}

#[derive(Deserialize, utoipa::IntoParams)]
pub(crate) struct PublicQuery {
    /// `zh-TW`、`en` 或 `es`；沒指定或不支援時用 `zh-TW`
    lang: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct PublicAnnouncement {
    id: Uuid,
    kind: String,
    /// 依請求語言選出的內文；該語言尚未翻譯時是 zh-TW
    text: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct PublicList {
    /// 維護模式是否開啟（登入頁據此顯示維護提示）
    maintenance: bool,
    announcements: Vec<PublicAnnouncement>,
}

fn clean_text(raw: &str, limit: TextLimit) -> Result<String, ApiError> {
    clean(raw, limit.max_chars, Lines::Multi)
        .ok_or_else(|| ApiError::bad_request("invalid_text", limit.message))
}

fn check_kind(kind: &str) -> Result<(), ApiError> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "invalid_kind",
            "公告類型只能是 general 或 downtime",
        ))
    }
}

fn check_period(starts: DateTime<Utc>, ends: Option<DateTime<Utc>>) -> Result<(), ApiError> {
    if DbTime::try_from(starts).is_err() {
        return Err(ApiError::bad_request(
            "invalid_period",
            "開始時間超出可用範圍",
        ));
    }
    if ends.is_some_and(|e| e <= starts) {
        return Err(ApiError::bad_request(
            "invalid_period",
            "結束時間必須晚於開始時間",
        ));
    }
    Ok(())
}

async fn resolve_translations(
    state: &AppState,
    text: &str,
    zh_changed: bool,
    raw_en: Option<&str>,
    raw_es: Option<&str>,
    current_en: Option<&str>,
    current_es: Option<&str>,
) -> Result<ResolvedTranslations, ApiError> {
    let manual = |raw: Option<&str>, old: Option<&str>| match raw {
        Some(t) if old == Some(t.trim()) => Ok(old.map(str::to_owned)),
        Some(t) => clean_text(t, TRANSLATION_LIMIT).map(Some),
        None => Ok(None),
    };
    let manual_en = manual(raw_en, current_en)?;
    let manual_es = manual(raw_es, current_es)?;
    let (auto_en, auto_es) = translate_pair(
        state,
        text,
        zh_changed && manual_en.is_none(),
        zh_changed && manual_es.is_none(),
    )
    .await;
    let mut auto = [auto_en, auto_es];

    let mut en = TranslationUpdate::Keep;
    let mut es = TranslationUpdate::Keep;
    let mut touched = Vec::new();
    let mut failed = Vec::new();
    for (i, (code, _)) in TRANSLATED.into_iter().enumerate() {
        let manual = if code == "en" { &manual_en } else { &manual_es };
        let update = if let Some(m) = manual {
            TranslationUpdate::Set(m.clone())
        } else if zh_changed {
            // 內文改了：用新譯文覆蓋舊譯文；失敗時舊譯文已過期，清掉並標示待完成
            match auto[i].take() {
                Some(translated) => TranslationUpdate::Set(translated),
                None => {
                    failed.push(code.to_string());
                    TranslationUpdate::Clear
                }
            }
        } else {
            continue;
        };
        touched.push(code.to_string());
        if code == "en" {
            en = update;
        } else {
            es = update;
        }
    }
    Ok(ResolvedTranslations {
        en,
        es,
        touched,
        failed,
    })
}

/// 目前有效的公告：已啟用，且現在在起訖時間之間；新的在前。
#[utoipa::path(
    get,
    path = "/api/announcements",
    tag = "announcements",
    summary = "目前有效的公告與維護模式狀態（免登入）",
    description = "登入頁也要顯示，所以不需登入。只回傳目前有效的公告，依 `lang` 選版本（沒有該語言的譯文時用 zh-TW）；不含管理欄位。公告內容視為公開資訊。",
    params(PublicQuery),
    security(()),
    responses((status = 200, description = "有效公告與維護模式是否開啟", body = PublicList))
)]
pub(crate) async fn public_list(
    State(state): State<AppState>,
    Query(q): Query<PublicQuery>,
) -> Result<Json<PublicList>, ApiError> {
    let rows: Vec<PublicRow> = sqlx::query_as(
        "SELECT id, kind, text_zh_tw, text_en, text_es FROM announcements
         WHERE enabled AND starts_at <= now() AND (ends_at IS NULL OR ends_at > now())
         ORDER BY created_at DESC, id",
    )
    .fetch_all(&state.pool)
    .await?;
    let lang = q.lang.as_deref().unwrap_or("zh-TW");
    let announcements = rows
        .into_iter()
        .map(|row| {
            let text = match lang {
                "en" => row.text_en,
                "es" => row.text_es,
                _ => None,
            }
            .unwrap_or(row.text_zh_tw);
            PublicAnnouncement {
                id: row.id,
                kind: row.kind,
                text,
            }
        })
        .collect();
    Ok(Json(PublicList {
        maintenance: state.maintenance.is_on(&state.pool).await,
        announcements,
    }))
}

#[utoipa::path(
    get,
    path = "/api/admin/announcements",
    tag = "announcements",
    summary = "所有公告（管理者）",
    responses((status = 200, description = "含停用與已過期的公告，新的在前", body = [AnnouncementView]))
)]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<Vec<AnnouncementView>>, ApiError> {
    Ok(Json(
        sqlx::query_as(concat!(
            "SELECT ",
            view_columns!(),
            " FROM announcements ORDER BY created_at DESC, id"
        ))
        .fetch_all(&state.pool)
        .await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/admin/announcements",
    tag = "announcements",
    summary = "新增公告（管理者）",
    description = "儲存時把內文翻譯成 en、es；翻譯失敗時公告仍以 zh-TW 生效，該語言列入 `pending_languages` 並自動重試。",
    request_body = NewAnnouncement,
    responses(
        (status = 201, description = "已建立", body = AnnouncementView),
        (status = 400, description = "invalid_request、invalid_text、invalid_kind、invalid_period", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn create(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    body: Result<Json<NewAnnouncement>, JsonRejection>,
) -> Result<(StatusCode, Json<AnnouncementView>), ApiError> {
    let Json(b) = body.map_err(ApiError::invalid_request_body)?;
    check_kind(&b.kind)?;
    let text = clean_text(&b.text_zh_tw, TEXT_LIMIT)?;
    let starts = b.starts_at.unwrap_or_else(Utc::now);
    check_period(starts, b.ends_at)?;

    let (en, es) = translate_pair(&state, &text, true, true).await;
    let pending: Vec<String> = TRANSLATED
        .into_iter()
        .zip([&en, &es])
        .filter(|(_, translated)| translated.is_none())
        .map(|((code, _), _)| code.to_string())
        .collect();

    let mut tx = state.pool.begin().await?;
    let view: AnnouncementView = sqlx::query_as(concat!(
        "INSERT INTO announcements (kind, text_zh_tw, text_en, text_es, pending_languages, starts_at, ends_at, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING ",
        view_columns!()
    ))
    .bind(&b.kind)
    .bind(&text)
    .bind(&en)
    .bind(&es)
    .bind(&pending)
    .bind(starts)
    .bind(b.ends_at)
    .bind(b.enabled.unwrap_or(true))
    .fetch_one(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::AnnouncementCreated,
            &view.id.to_string(),
        ),
    )
    .await?;
    tx.commit().await?;
    if !view.pending_languages.is_empty() {
        schedule_retry(&state, view.id);
    }
    Ok((StatusCode::CREATED, Json(view)))
}

#[utoipa::path(
    patch,
    path = "/api/admin/announcements/{id}",
    tag = "announcements",
    summary = "修改或啟停公告（管理者）",
    description = "沒帶的欄位保留，`ends_at: null` 清除結束時間。改 zh-TW 內文會重新翻譯並覆蓋 en、es 譯文；同次請求手動給的譯文優先。",
    params(("id" = Uuid, Path, description = "公告 ID")),
    request_body = AnnouncementPatch,
    responses(
        (status = 200, description = "已更新", body = AnnouncementView),
        (status = 400, description = "invalid_request、empty_update、invalid_text、invalid_kind、invalid_period", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn update(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<AnnouncementPatch>, JsonRejection>,
) -> Result<Json<AnnouncementView>, ApiError> {
    let Json(b) = body.map_err(ApiError::invalid_request_body)?;
    if b.kind.is_none()
        && b.text_zh_tw.is_none()
        && b.text_en.is_none()
        && b.text_es.is_none()
        && b.starts_at.is_none()
        && b.ends_at.is_none()
        && b.enabled.is_none()
    {
        return Err(ApiError::bad_request("empty_update", "沒有要修改的欄位"));
    }
    if let Some(kind) = &b.kind {
        check_kind(kind)?;
    }
    let current: AnnouncementView = sqlx::query_as(concat!(
        "SELECT ",
        view_columns!(),
        " FROM announcements WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;

    let starts = b.starts_at.unwrap_or(current.starts_at);
    let ends = b.ends_at.unwrap_or(current.ends_at);
    check_period(starts, ends)?;

    let text = match &b.text_zh_tw {
        // 沒改動就照舊收下：上限調低之前的長公告仍能修改其他欄位（S-22）
        Some(raw) if raw.trim() == current.text_zh_tw => current.text_zh_tw.clone(),
        Some(raw) => clean_text(raw, TEXT_LIMIT)?,
        None => current.text_zh_tw.clone(),
    };
    let zh_changed = text != current.text_zh_tw;
    let resolved = resolve_translations(
        &state,
        &text,
        zh_changed,
        b.text_en.as_deref(),
        b.text_es.as_deref(),
        current.text_en.as_deref(),
        current.text_es.as_deref(),
    )
    .await?;

    // 翻譯可能等很久，期間其他管理者可能改過這則公告：只寫這次請求真正要改的欄位，
    // 其餘欄位保留資料庫當下的值，不用一開始讀到的舊快照整列寫回（#527）。
    // 起訖時間以合併後的結果再檢查一次，衝突時不寫入。
    let mut tx = state.pool.begin().await?;
    let view: Option<AnnouncementView> = sqlx::query_as(concat!(
        "UPDATE announcements SET
             kind = COALESCE($2, kind),
             text_zh_tw = COALESCE($3, text_zh_tw),
             text_en = CASE WHEN $4 THEN $5 ELSE text_en END,
             text_es = CASE WHEN $6 THEN $7 ELSE text_es END,
             pending_languages = ARRAY(
                 SELECT p FROM unnest(pending_languages) AS p WHERE p <> ALL($8::text[])
             ) || $9::text[],
             starts_at = COALESCE($10, starts_at),
             ends_at = CASE WHEN $11 THEN $12 ELSE ends_at END,
             enabled = COALESCE($13, enabled),
             updated_at = now()
         WHERE id = $1
           AND (
               (CASE WHEN $11 THEN $12 ELSE ends_at END) IS NULL
               OR (CASE WHEN $11 THEN $12 ELSE ends_at END) > COALESCE($10, starts_at)
           )
         RETURNING ",
        view_columns!()
    ))
    .bind(id)
    .bind(b.kind.as_deref())
    .bind(zh_changed.then_some(&text))
    .bind(resolved.en.touches())
    .bind(resolved.en.into_text())
    .bind(resolved.es.touches())
    .bind(resolved.es.into_text())
    .bind(&resolved.touched)
    .bind(&resolved.failed)
    .bind(b.starts_at)
    .bind(b.ends_at.is_some())
    .bind(b.ends_at.flatten())
    .bind(b.enabled)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(view) = view else {
        // 沒寫入：公告已被刪除，或與期間其他修改合併後的起訖時間不合法
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM announcements WHERE id = $1)")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        return Err(if exists {
            ApiError::bad_request("invalid_period", "結束時間必須晚於開始時間")
        } else {
            ApiError::not_found()
        });
    };
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::AnnouncementUpdated,
            &id.to_string(),
        ),
    )
    .await?;
    tx.commit().await?;
    if !view.pending_languages.is_empty() {
        schedule_retry(&state, id);
    }
    Ok(Json(view))
}

#[utoipa::path(
    post,
    path = "/api/admin/announcements/{id}/retranslate",
    tag = "announcements",
    summary = "立即重新翻譯待完成的譯文（管理者）",
    description = "重試這則公告標示待完成的 en、es 譯文，供自動重試用完或重啟後使用；已完成與手動輸入的譯文不動。仍失敗的語言保留待完成，並再排入自動重試。",
    params(("id" = Uuid, Path, description = "公告 ID")),
    responses(
        (status = 200, description = "重試後的公告", body = AnnouncementView),
        (status = 404, description = "not_found", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn retranslate(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<AnnouncementView>, ApiError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM announcements WHERE id = $1)")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    if !exists {
        return Err(ApiError::not_found());
    }
    retry_pending_translation(&state, id).await;
    let view: AnnouncementView = sqlx::query_as(concat!(
        "SELECT ",
        view_columns!(),
        " FROM announcements WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    // 譯文由重試流程自己寫入，這裡只剩稽核要寫
    let mut tx = state.pool.begin().await?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::AnnouncementRetranslated,
            &id.to_string(),
        ),
    )
    .await?;
    tx.commit().await?;
    if !view.pending_languages.is_empty() {
        schedule_retry(&state, id);
    }
    Ok(Json(view))
}

#[utoipa::path(
    delete,
    path = "/api/admin/announcements/{id}",
    tag = "announcements",
    summary = "刪除公告（管理者）",
    params(("id" = Uuid, Path, description = "公告 ID")),
    responses((status = 204, description = "已刪除"))
)]
pub(crate) async fn remove(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.pool.begin().await?;
    let deleted = sqlx::query("DELETE FROM announcements WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::AnnouncementDeleted,
            &id.to_string(),
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

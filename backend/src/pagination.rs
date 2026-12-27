use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::error::ApiError;

/// PostgreSQL 的 timestamptz 最早能存的時間：西元前 4714 年 11 月 24 日 00:00 UTC（格里曆）。
/// 晚的一端不必檢查：chrono 能表示的最晚時間仍在資料庫範圍內。
const EARLIEST_DB_TIMESTAMP: i64 = -210_866_803_200;

/// 資料庫存得下的時間。查詢條件與游標的時間都用這個型別，超出範圍的值在解析時就被拒絕。
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Deserialize, Serialize, sqlx::Type)]
#[serde(try_from = "DateTime<Utc>")]
#[sqlx(transparent)]
pub struct DbTime(DateTime<Utc>);

impl DbTime {
    /// 只給系統自己產生或從資料庫讀出的時間用，這些一定在範圍內。
    pub fn trusted(time: DateTime<Utc>) -> Self {
        Self(time)
    }
}

impl TryFrom<DateTime<Utc>> for DbTime {
    type Error = &'static str;

    fn try_from(time: DateTime<Utc>) -> Result<Self, Self::Error> {
        if time.timestamp() < EARLIEST_DB_TIMESTAMP {
            return Err("time is before the earliest supported date");
        }
        Ok(Self(time))
    }
}

#[derive(Default, Deserialize)]
pub struct Pagination {
    limit: Option<String>,
    cursor: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

impl Pagination {
    pub fn limit(&self) -> Result<usize, ApiError> {
        match self.limit.as_deref() {
            None => Ok(50),
            Some(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=200).contains(n))
                .ok_or_else(|| ApiError::bad_request("invalid_limit", "分頁大小不正確")),
            Some(_) => Err(ApiError::bad_request("invalid_limit", "分頁大小不正確")),
        }
    }

    pub fn cursor<T: DeserializeOwned>(&self, resource: &str) -> Result<Option<T>, ApiError> {
        let Some(raw) = &self.cursor else {
            return Ok(None);
        };
        let invalid = || ApiError::invalid_cursor();
        if raw.len() > 4096 {
            return Err(invalid());
        }
        let bytes = URL_SAFE_NO_PAD.decode(raw).map_err(|_| invalid())?;
        let (version, kind, key): (u8, String, T) =
            serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if version != 1 || kind != resource {
            return Err(invalid());
        }
        Ok(Some(key))
    }

    /// 驗證游標所屬資源與篩選指紋一致；不一致時回 `400 invalid_cursor`。
    pub fn filtered_cursor<T: DeserializeOwned>(
        &self,
        resource: &str,
        filter: &str,
        cursor_filter: impl FnOnce(&T) -> &str,
    ) -> Result<Option<T>, ApiError> {
        let cursor: Option<T> = self.cursor(resource)?;
        if let Some(ref c) = cursor
            && cursor_filter(c) != filter
        {
            return Err(ApiError::invalid_cursor());
        }
        Ok(cursor)
    }
}

/// 驗證時間篩選區間：`from` 必須嚴格早於 `to`，否則回 `400 invalid_filter`。
pub fn validate_time_range(from: Option<DbTime>, to: Option<DbTime>) -> Result<(), ApiError> {
    if let (Some(from), Some(to)) = (from, to)
        && from >= to
    {
        return Err(ApiError::invalid_filter());
    }
    Ok(())
}

/// 查詢 limit + 1 筆，僅在還有下一頁時，以本頁最後一筆產生游標。
pub fn page<T, K: Serialize>(
    mut rows: Vec<T>,
    limit: usize,
    resource: &str,
    key: impl FnOnce(&T) -> K,
) -> Result<Page<T>, ApiError> {
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next_cursor = if more {
        let last = rows.last().ok_or_else(ApiError::internal)?;
        let bytes =
            serde_json::to_vec(&(1u8, resource, key(last))).map_err(|_| ApiError::internal())?;
        Some(URL_SAFE_NO_PAD.encode(bytes))
    } else {
        None
    };
    Ok(Page {
        items: rows,
        next_cursor,
    })
}

pub const MAX_SEARCH_CHARS: usize = 100;

/// 驗證並正規化 `?q=`：去前後空白；空白或超過上限回 `400 invalid_filter`。
pub fn search_term(raw: Option<&str>) -> Result<Option<&str>, ApiError> {
    match raw.map(str::trim) {
        None => Ok(None),
        Some(q) if q.is_empty() || q.chars().count() > MAX_SEARCH_CHARS => {
            Err(ApiError::invalid_filter())
        }
        Some(q) => Ok(Some(q)),
    }
}

/// 把搜尋字串轉成 `ILIKE ... ESCAPE '\'` 的樣式：跳脫萬用字元，前後加 `%`（不分大小寫的子字串）。
pub fn like_pattern(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 2);
    out.push('%');
    for c in q.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// 篩選條件（正規化後）的雜湊，放進游標：換條件後沿用舊游標會被拒絕。
/// 雜湊不可逆，所以游標不會帶出姓名或電子郵件。
pub fn fingerprint(filters: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(filters).unwrap_or_default();
    URL_SAFE_NO_PAD.encode(&Sha256::digest(bytes)[..8])
}

/// `?archived=` 只接受 `true` 或 `false`；沒帶代表 `false`，其他值回 400。
pub fn parse_archived(raw: Option<&str>) -> Result<bool, ApiError> {
    match raw {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ApiError::bad_request(
            "invalid_archived",
            "archived 只能是 true 或 false",
        )),
    }
}

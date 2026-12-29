use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use uuid::Uuid;

tokio::task_local! {
    pub static REQUEST_ID: String;
}

#[derive(Clone, Copy)]
pub(crate) struct ErrorCode(pub &'static str);

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
    pub target: Option<&'static str>,
}

impl ApiError {
    pub const fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
            target: None,
        }
    }

    pub const fn with_target(mut self, target: &'static str) -> Self {
        self.target = Some(target);
        self
    }

    pub const fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", "請先登入")
    }

    pub const fn forbidden(code: &'static str, message: &'static str) -> Self {
        Self::new(StatusCode::FORBIDDEN, code, message)
    }

    pub const fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "找不到資源")
    }

    pub const fn bad_request(code: &'static str, message: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub const fn conflict(code: &'static str, message: &'static str) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    pub const fn no_permission() -> Self {
        Self::forbidden("forbidden", "沒有權限")
    }

    pub const fn reply_in_progress() -> Self {
        Self::conflict("reply_in_progress", "AI 正在回覆中")
    }

    pub const fn conversation_ended() -> Self {
        Self::conflict("conversation_ended", "對話已結束")
    }

    pub const fn classroom_archived() -> Self {
        Self::conflict("classroom_archived", "教室已封存")
    }

    pub const fn invalid_title() -> Self {
        Self::bad_request("invalid_title", "標題不可為空，且最多 100 個字元")
    }

    pub const fn invalid_cursor() -> Self {
        Self::bad_request("invalid_cursor", "分頁游標不正確")
    }

    pub const fn invalid_message() -> Self {
        Self::bad_request("invalid_message", "訊息長度不符")
    }

    pub const fn invalid_language() -> Self {
        Self::bad_request("invalid_language", "不支援的語言")
    }

    pub const fn invalid_filter() -> Self {
        Self::bad_request("invalid_filter", "篩選條件不正確")
    }

    pub const fn invalid_email() -> Self {
        Self::bad_request("invalid_email", "電子郵件格式不正確")
    }

    pub fn invalid_request_body(_: JsonRejection) -> Self {
        Self::bad_request("invalid_request", "請求格式不正確")
    }

    pub const fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "系統發生錯誤，請稍後再試",
        )
    }
}

/// 解析路徑參數中的 UUID；格式不合法時回 `404 not_found`，避免洩漏資源是否存在。
pub fn parse_uuid_or_not_found(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| ApiError::not_found())
}

/// 判斷是否為 PostgreSQL 唯一約束衝突（SQLSTATE 23505），可選擇性比對約束名稱。
pub fn is_unique_violation(e: &sqlx::Error, constraint: Option<&str>) -> bool {
    e.as_database_error().is_some_and(|d| {
        d.code().as_deref() == Some("23505")
            && constraint.is_none_or(|name| d.constraint() == Some(name))
    })
}

/// 資料庫錯誤的安全摘要：只含 SQLSTATE，不含錯誤訊息。
pub fn db_error_class(e: &sqlx::Error) -> String {
    e.as_database_error()
        .and_then(|d| d.code().map(|c| c.to_string()))
        .unwrap_or_else(|| "non-database".to_string())
}

/// 收尾時的資料庫寫入：失敗只記錄錯誤類別與正在做的事，呼叫端照常結束。
pub fn log_db_failure<T>(result: Result<T, sqlx::Error>, operation: &'static str) {
    if let Err(e) = result {
        tracing::error!(class = %db_error_class(&e), operation, "database write failed");
    }
}

/// PostgreSQL 拒收文字內容時的 SQLSTATE：text 是 22021（character_not_in_repertoire），
/// jsonb 是 22P05（untranslatable_character）。Rust 的字串必為合法 UTF-8，所以只會是含空字元（U+0000）。
const UNSTORABLE_TEXT: [&str; 2] = ["22021", "22P05"];

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        let class = db_error_class(&e);
        if UNSTORABLE_TEXT.contains(&class.as_str()) {
            tracing::warn!(%class, "database rejected text content");
            return Self::bad_request("bad_request", "內容含有無法儲存的字元");
        }
        tracing::error!(%class, "database error");
        Self::internal()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let request_id = REQUEST_ID.try_with(|id| id.clone()).unwrap_or_default();
        let mut error = json!({
            // S-12.1：只回 code 與 request_id，由前端依 code 查翻譯
            "code": self.code,
            "request_id": request_id,
        });
        if let Some(target) = self.target {
            error["target"] = json!(target);
        }
        let mut response = (self.status, Json(json!({ "error": error }))).into_response();
        response.extensions_mut().insert(ErrorCode(self.code));
        response
    }
}

/// OpenAPI 用的錯誤本文型別（只描述格式，實際輸出見 `ApiError::into_response`）。
#[derive(utoipa::ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(utoipa::ToSchema)]
pub struct ErrorDetail {
    /// 錯誤碼，前端依此顯示翻譯文字（S-12.1）
    pub code: String,
    pub request_id: String,
    /// 只有少數錯誤帶：指出是請求中的哪一項（例如 `primary`、`fallback_1`）
    #[schema(required = false)]
    pub target: Option<String>,
}

/// 幾乎所有需要登入的端點共有的錯誤回應。
#[derive(utoipa::IntoResponses)]
#[allow(dead_code)]
pub enum CommonErrors {
    /// 未登入（`unauthorized`）
    #[response(status = 401)]
    Unauthorized(#[to_schema] ErrorBody),
    /// 角色不符、名單外、帳號停用、須先改密碼或 CSRF（`forbidden`／`not_enrolled`／`account_disabled`／`password_change_required`／`csrf`）
    #[response(status = 403)]
    Forbidden(#[to_schema] ErrorBody),
    /// 資源不存在或不屬於你（`not_found`）
    #[response(status = 404)]
    NotFound(#[to_schema] ErrorBody),
    /// 系統錯誤（`internal`）
    #[response(status = 500)]
    Internal(#[to_schema] ErrorBody),
}

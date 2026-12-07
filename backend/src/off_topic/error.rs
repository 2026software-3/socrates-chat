use std::error::Error;
use std::fmt;

use serde_json::Value;

pub enum DetectorError {
    // 原有錯誤
    MissingApiKey,
    EmptyInput(&'static str),
    EmptyInstructions,
    InvalidThreshold(f64),
    MissingDecision,
    UnexpectedAnswerType(String),
    MissingProbability,
    InvalidProbability(f64),

    // 新增錯誤
    Unauthorized,
    Forbidden,
    RateLimited,
    QuotaExceeded,
    Timeout,
    ConnectionError,
    ServerError(u16),
    InvalidResponse,
    HttpStatus(u16),
    TransportError,
    ClientConfiguration,
}

impl DetectorError {
    /// 根據 HTTP 狀態及結構化錯誤內容分類。
    pub fn from_http_status(status: u16, body: Option<&[u8]>) -> Self {
        match status {
            401 => Self::Unauthorized,
            403 => Self::Forbidden,
            408 | 504 => Self::Timeout,

            429 => {
                if is_quota_exceeded(body) {
                    Self::QuotaExceeded
                } else {
                    Self::RateLimited
                }
            }

            500..=599 => Self::ServerError(status),

            _ => Self::HttpStatus(status),
        }
    }

    /// 固定錯誤代碼，供未來後端日誌及統計使用。
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingApiKey => "missing_api_key",
            Self::EmptyInput(_) => "empty_input",
            Self::EmptyInstructions => "empty_instructions",
            Self::InvalidThreshold(_) => "invalid_threshold",
            Self::MissingDecision => "missing_decision",
            Self::UnexpectedAnswerType(_) => "unexpected_answer_type",
            Self::MissingProbability => "missing_probability",
            Self::InvalidProbability(_) => "invalid_probability",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::RateLimited => "rate_limited",
            Self::QuotaExceeded => "quota_exceeded",
            Self::Timeout => "timeout",
            Self::ConnectionError => "connection_error",
            Self::ServerError(_) => "server_error",
            Self::InvalidResponse => "invalid_response",
            Self::HttpStatus(_) => "http_status",
            Self::TransportError => "transport_error",
            Self::ClientConfiguration => "client_configuration",
        }
    }
}

/// 只檢查固定的錯誤代碼，不使用外部錯誤訊息。
fn is_quota_exceeded(body: Option<&[u8]>) -> bool {
    let Some(body) = body else {
        return false;
    };

    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return false;
    };

    let Some(error) = value.get("error") else {
        return false;
    };

    ["code", "type"]
        .iter()
        .any(|field| error.get(*field).and_then(Value::as_str) == Some("insufficient_quota"))
}

impl fmt::Display for DetectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingApiKey => {
                write!(f, "尚未設定 API Key")
            }

            Self::EmptyInput(_) => {
                write!(f, "必要輸入欄位不可為空")
            }

            Self::EmptyInstructions => {
                write!(f, "Instructions 不可為空")
            }

            Self::InvalidThreshold(_) => {
                write!(f, "無效的判斷門檻")
            }

            Self::MissingDecision => {
                write!(f, "找不到離題判斷結果")
            }

            Self::UnexpectedAnswerType(_) => {
                write!(f, "非預期的 API 回傳類型")
            }

            Self::MissingProbability => {
                write!(f, "API 未回傳機率")
            }

            Self::InvalidProbability(_) => {
                write!(f, "API 回傳無效機率")
            }

            Self::Unauthorized => {
                write!(f, "API 認證失敗")
            }

            Self::Forbidden => {
                write!(f, "API 存取權限不足")
            }

            Self::RateLimited => {
                write!(f, "API 請求受到限制")
            }

            Self::QuotaExceeded => {
                write!(f, "API 使用額度不足")
            }

            Self::Timeout => {
                write!(f, "API 請求逾時")
            }

            Self::ConnectionError => {
                write!(f, "無法連線至 API")
            }

            Self::ServerError(status) => {
                write!(f, "API 伺服器異常：HTTP {}", status)
            }

            Self::InvalidResponse => {
                write!(f, "無法解析 API 回傳資料")
            }

            Self::HttpStatus(status) => {
                write!(f, "API 請求失敗：HTTP {}", status)
            }

            Self::TransportError => {
                write!(f, "API 資料傳輸失敗")
            }

            Self::ClientConfiguration => {
                write!(f, "HTTP Client 設定錯誤")
            }
        }
    }
}

/// Debug 同樣不輸出外部原始錯誤資料。
impl fmt::Debug for DetectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DetectorError")
            .field("code", &self.code())
            .field("message", &self.to_string())
            .finish()
    }
}

impl Error for DetectorError {}

impl From<reqwest::Error> for DetectorError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_connect() {
            Self::ConnectionError
        } else if error.is_decode() {
            Self::InvalidResponse
        } else if error.is_builder() {
            Self::ClientConfiguration
        } else if let Some(status) = error.status() {
            Self::from_http_status(status.as_u16(), None)
        } else {
            Self::TransportError
        }
    }
}

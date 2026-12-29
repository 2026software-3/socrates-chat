//! Bounded HTTP JSON body readers shared across external book and web search clients.
use serde_json::Value;

use crate::observability::diagnostics::Failure;

pub(super) const MAX_JSON_BYTES: usize = 1_000_000;

pub(super) enum BodyError {
    Timeout,
    ConnectionFailed,
    InvalidOutput,
}

impl BodyError {
    pub(super) fn into_failure(self) -> Failure {
        match self {
            Self::Timeout => Failure::Timeout,
            Self::ConnectionFailed => Failure::ConnectionFailed,
            Self::InvalidOutput => Failure::InvalidOutput,
        }
    }
}

/// Read up to `MAX_JSON_BYTES` from a successful HTTP response and parse it as JSON.
pub(super) async fn read_json(mut response: reqwest::Response) -> Result<Value, BodyError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|err| {
        if err.is_timeout() {
            BodyError::Timeout
        } else {
            BodyError::ConnectionFailed
        }
    })? {
        if bytes.len() + chunk.len() > MAX_JSON_BYTES {
            return Err(BodyError::InvalidOutput);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| BodyError::InvalidOutput)
}

/// Best-effort bounded read for non-2xx responses so callers can still classify status errors
/// even if the body exceeds `MAX_JSON_BYTES` or truncates mid-stream.
pub(super) async fn read_error_bytes(mut response: reqwest::Response) -> Vec<u8> {
    let mut bytes = Vec::new();
    while let Ok(Some(part)) = response.chunk().await {
        if bytes.len() + part.len() > MAX_JSON_BYTES {
            break;
        }
        bytes.extend_from_slice(&part);
    }
    bytes
}

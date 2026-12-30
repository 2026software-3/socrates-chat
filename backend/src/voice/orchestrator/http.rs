use std::time::Duration;

use async_trait::async_trait;
use reqwest::multipart;
use serde_json::{Value, json};

use crate::{
    ai::read_bounded_body,
    voice::{
        upstream::{self, MAX_TRANSCRIPT_BYTES, SpeechFormat},
        with_traceparent,
    },
};

/// 辨識遇到暫時性錯誤（節點逾時、5xx、連不上）時，同一段音訊再試的間隔；用完還失敗才放棄這一句。
/// 學生說的話不能因為一次網路抖動就丟掉。
#[doc(hidden)]
pub const ASR_RETRY_DELAYS: [Duration; 2] =
    [Duration::from_millis(300), Duration::from_millis(800)];
/// 一段音訊從送出辨識到放棄的總時限（含重試）。逾時就放棄這一句，不能讓後面的句子無限期排在它後面。
const ASR_TOTAL_BUDGET: Duration = Duration::from_secs(45);

/// 語音端點錯誤；只帶內部狀態類別，不含原文或 URL。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceBackendError {
    /// 這個請求本身被拒或回應不能用（4xx、格式不符）：換節點也沒用，不影響節點的健康判斷
    Failed,
    /// 節點出錯或逾時（5xx、重新導向、逾時、回應超過大小上限、其他傳輸錯誤）：可換節點重試，但不計入健康判斷
    /// （學生的輸入可能造成，只有背景探測能降級節點）
    ServerError,
    /// 連不上節點（連線被拒、DNS 失敗）：與輸入無關，計入連續失敗
    Unreachable,
}

impl VoiceBackendError {
    fn transport(error: &reqwest::Error) -> Self {
        if error.is_connect() {
            Self::Unreachable
        } else {
            Self::ServerError
        }
    }

    fn status(status: reqwest::StatusCode) -> Self {
        if status.is_server_error() || status.is_redirection() {
            Self::ServerError
        } else {
            Self::Failed
        }
    }
}

#[async_trait]
pub trait RealtimeAsr: Send + Sync {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError>;
}

#[async_trait]
pub trait RealtimeTts: Send + Sync {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError>;
}

/// 辨識一段音訊：暫時性錯誤（`ServerError`、`Unreachable`）依 [`ASR_RETRY_DELAYS`] 重試，
/// 請求本身被拒（`Failed`）不重試；整體受 [`ASR_TOTAL_BUDGET`] 限制。
#[doc(hidden)]
pub async fn transcribe_with_retry(
    asr: &dyn RealtimeAsr,
    wav_16k: Vec<u8>,
    iso_lang: &str,
) -> Result<String, VoiceBackendError> {
    let attempts = async {
        let mut delays = ASR_RETRY_DELAYS.iter();
        loop {
            match asr.transcribe(wav_16k.clone(), iso_lang).await {
                Err(err @ (VoiceBackendError::ServerError | VoiceBackendError::Unreachable)) => {
                    match delays.next() {
                        Some(delay) => tokio::time::sleep(*delay).await,
                        None => return Err(err),
                    }
                }
                other => return other,
            }
        }
    };
    tokio::time::timeout(ASR_TOTAL_BUDGET, attempts)
        .await
        .unwrap_or(Err(VoiceBackendError::ServerError))
}

pub struct HttpRealtimeAsr {
    http: reqwest::Client,
    base_url: String,
    model: String,
}

impl HttpRealtimeAsr {
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            http: upstream::client(Duration::from_secs(30)),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: model.into(),
        }
    }
}

#[async_trait]
impl RealtimeAsr for HttpRealtimeAsr {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError> {
        let part = multipart::Part::bytes(wav_16k)
            .file_name("speech.wav")
            .mime_str("audio/wav")
            .map_err(|_| VoiceBackendError::Failed)?;
        let form = multipart::Form::new()
            .part("file", part)
            .text("model", self.model.clone())
            .text("language", iso_lang.to_string());
        let req = with_traceparent(
            self.http
                .post(format!("{}/audio/transcriptions", self.base_url))
                .multipart(form),
        );
        let res = req.send().await.map_err(|e| {
            let class = crate::ai::AiError::transport(&e).class;
            tracing::warn!(?class, "realtime ASR transport failed");
            VoiceBackendError::transport(&e)
        })?;
        if !res.status().is_success() {
            tracing::warn!(status = %res.status(), "realtime ASR returned non-success status");
            return Err(VoiceBackendError::status(res.status()));
        }
        let body = read_bounded_body(res, MAX_TRANSCRIPT_BYTES)
            .await
            .ok_or(VoiceBackendError::ServerError)?;
        let body: Value = serde_json::from_slice(&body).map_err(|_| VoiceBackendError::Failed)?;
        body["text"]
            .as_str()
            .map(|t| t.trim().to_string())
            .ok_or(VoiceBackendError::Failed)
    }
}

pub struct HttpRealtimeTts {
    http: reqwest::Client,
    base_url: String,
    model: String,
    voice: Option<String>,
}

impl HttpRealtimeTts {
    pub fn new(
        base_url: impl Into<String>,
        model: impl Into<String>,
        voice: Option<String>,
    ) -> Self {
        Self {
            http: upstream::client(Duration::from_secs(45)),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: model.into(),
            voice,
        }
    }
}

#[async_trait]
impl RealtimeTts for HttpRealtimeTts {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError> {
        let mut payload = json!({
            "model": self.model,
            "input": text,
            "language": iso_lang,
            "response_format": "pcm",
        });
        if let Some(voice) = &self.voice {
            payload["voice"] = json!(voice);
        }
        let req = with_traceparent(
            self.http
                .post(format!("{}/audio/speech", self.base_url))
                .json(&payload),
        );
        let res = req.send().await.map_err(|e| {
            let class = crate::ai::AiError::transport(&e).class;
            tracing::warn!(?class, "realtime TTS transport failed");
            VoiceBackendError::transport(&e)
        })?;
        if !res.status().is_success() {
            tracing::warn!(status = %res.status(), "realtime TTS returned non-success status");
            return Err(VoiceBackendError::status(res.status()));
        }
        read_bounded_body(res, SpeechFormat::Pcm.max_bytes(text))
            .await
            .ok_or(VoiceBackendError::ServerError)
    }
}

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use reqwest::{Client, StatusCode, header::HeaderValue, redirect::Policy};
use serde::Deserialize;

use crate::observability::metrics::Metrics;

const ENDPOINT: &str = "https://translation.googleapis.com/language/translate/v2";
pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);
/// Google 403 錯誤的 `errors[].reason`（機器可讀，優先比對）。
const QUOTA_REASONS: [&str; 2] = ["dailyLimitExceeded", "userRateLimitExceeded"];
/// 同一 403 的 `error.message`（人類可讀，作為後備比對）。
const QUOTA_MESSAGES: [&str; 2] = ["Daily Limit Exceeded", "User Rate Limit Exceeded"];

#[doc(hidden)]
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Quota,
    Other,
}

#[derive(Deserialize)]
struct ErrorResponse {
    error: ApiError,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<ApiErrorItem>,
}

#[derive(Deserialize)]
struct ApiErrorItem {
    #[serde(default)]
    reason: String,
}

fn classify_forbidden(body: &str) -> Failure {
    let Ok(parsed) = serde_json::from_str::<ErrorResponse>(body) else {
        return Failure::Other;
    };
    let quota = QUOTA_MESSAGES.contains(&parsed.error.message.as_str())
        || parsed
            .error
            .errors
            .iter()
            .any(|item| QUOTA_REASONS.contains(&item.reason.as_str()));
    if quota {
        Failure::Quota
    } else {
        Failure::Other
    }
}

#[doc(hidden)]
#[derive(Clone)]
pub struct GoogleTranslation {
    http: Client,
    key: HeaderValue,
    metrics: Arc<Metrics>,
}

impl GoogleTranslation {
    #[doc(hidden)]
    pub fn new(key: &str) -> Option<Self> {
        Self::with_metrics(key, Arc::default())
    }

    #[doc(hidden)]
    pub fn with_metrics_no_proxy(key: &str, metrics: Arc<Metrics>) -> Option<Self> {
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let mut key = HeaderValue::from_str(key).ok()?;
        key.set_sensitive(true);
        Some(Self {
            http: Client::builder()
                .redirect(Policy::none())
                .no_proxy()
                .build()
                .ok()?,
            key,
            metrics,
        })
    }

    pub(crate) fn with_metrics(key: &str, metrics: Arc<Metrics>) -> Option<Self> {
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let mut key = HeaderValue::from_str(key).ok()?;
        key.set_sensitive(true);
        Some(Self {
            http: Client::builder().redirect(Policy::none()).build().ok()?,
            key,
            metrics,
        })
    }

    pub(crate) async fn translate<const N: usize>(
        &self,
        source: &str,
        target: &str,
        text: [&str; N],
    ) -> Option<[String; N]> {
        self.translate_endpoint(ENDPOINT, source, target, text)
            .await
    }

    #[doc(hidden)]
    pub async fn translate_endpoint<const N: usize>(
        &self,
        endpoint: &str,
        source: &str,
        target: &str,
        text: [&str; N],
    ) -> Option<[String; N]> {
        crate::observability::telemetry::in_component_span(
            "translation",
            "google_translate",
            async {
                let started = Instant::now();
                let result = self.translate_at(endpoint, source, target, text).await;
                let outcome = match &result {
                    Ok(_) => "ok",
                    Err(Failure::Quota) => "quota",
                    Err(Failure::Other) => "error",
                };
                self.metrics
                    .record_translation("google", outcome, started.elapsed());
                match result {
                    Ok(translated) => Some(translated),
                    Err(Failure::Quota) => {
                        tracing::warn!(
                            provider = "google",
                            outcome = "quota",
                            "google translation quota exceeded; falling back to AI"
                        );
                        None
                    }
                    Err(Failure::Other) => {
                        tracing::warn!(
                            provider = "google",
                            outcome = "error",
                            "google translation failed; falling back to AI"
                        );
                        None
                    }
                }
            },
        )
        .await
    }

    #[doc(hidden)]
    pub async fn translate_at<const N: usize>(
        &self,
        endpoint: &str,
        source: &str,
        target: &str,
        text: [&str; N],
    ) -> Result<[String; N], Failure> {
        #[derive(Deserialize)]
        struct Response {
            data: Data,
        }
        #[derive(Deserialize)]
        struct Data {
            translations: Vec<Translation>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Translation {
            translated_text: String,
        }

        let text = text.map(|value| crate::ai::pii::mask(value.to_owned()));
        let response = self
            .http
            .post(endpoint)
            .header("x-goog-api-key", self.key.clone())
            .timeout(TIMEOUT)
            .json(&serde_json::json!({
                "q": text.as_slice(),
                "source": source,
                "target": target,
                "format": "text",
            }))
            .send()
            .await
            .map_err(|_| Failure::Other)?;
        if response.status() == StatusCode::FORBIDDEN {
            let body = response.text().await.unwrap_or_default();
            return Err(classify_forbidden(&body));
        }
        let response: Response = response
            .error_for_status()
            .map_err(|_| Failure::Other)?
            .json()
            .await
            .map_err(|_| Failure::Other)?;
        let translations: [String; N] = response
            .data
            .translations
            .into_iter()
            .map(|item| item.translated_text)
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| Failure::Other)?;
        let placeholders = ["{n}", "[EMAIL]", "[NATIONAL_ID]", "[STUDENT_ID]", "[PHONE]"];
        let placeholders_match = text
            .iter()
            .zip(&translations)
            .all(|(original, translated)| {
                placeholders.iter().all(|placeholder| {
                    original.matches(*placeholder).count()
                        == translated.matches(*placeholder).count()
                })
            });
        if placeholders_match {
            Ok(translations)
        } else {
            Err(Failure::Other)
        }
    }
}

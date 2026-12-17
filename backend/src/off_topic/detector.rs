use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::time::Instant;

use crate::off_topic::config::{API_URL, DetectorConfig};
use crate::off_topic::error::DetectorError;

// ================================
// API 回傳資料結構
// ================================

#[derive(Deserialize)]
struct DecisionResponse {
    answers: Vec<DecisionAnswer>,
}

#[derive(Deserialize)]
struct DecisionAnswer {
    #[serde(rename = "type")]
    answer_type: String,
    name: String,
    probability: Option<f64>,
}

// ================================
// 公開判斷結果
// ================================

#[derive(Debug, Clone)]
pub struct DetectionResult {
    pub probability: f64,
    pub threshold: f64,
    pub is_off_topic: bool,
    pub latency_ms: f64,
}

// ================================
// 離題判斷器
// ================================

pub struct OffTopicDetector {
    client: Client,
    api_key: String,
    config: DetectorConfig,
    endpoint: reqwest::Url,
}

impl OffTopicDetector {
    pub fn new(api_key: impl Into<String>, config: DetectorConfig) -> Result<Self, DetectorError> {
        let endpoint =
            reqwest::Url::parse(API_URL).map_err(|_| DetectorError::ClientConfiguration)?;

        Self::build(api_key, config, endpoint)
    }

    /// 共用的判斷器建構函式。
    fn build(
        api_key: impl Into<String>,
        config: DetectorConfig,
        endpoint: reqwest::Url,
    ) -> Result<Self, DetectorError> {
        config.validate()?;

        let api_key = api_key.into();

        if api_key.trim().is_empty() {
            return Err(DetectorError::MissingApiKey);
        }

        let builder = Client::builder()
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none());

        #[cfg(test)]
        let builder = builder.no_proxy();

        let client = builder.build()?;

        Ok(Self {
            client,
            api_key,
            config,
            endpoint,
        })
    }

    /// 僅供本機 HTTP 單元測試使用。
    #[cfg(test)]
    fn with_test_endpoint(
        config: DetectorConfig,
        endpoint: reqwest::Url,
    ) -> Result<Self, DetectorError> {
        if endpoint.scheme() != "http" || endpoint.host_str() != Some("127.0.0.1") {
            return Err(DetectorError::ClientConfiguration);
        }

        Self::build("test-key", config, endpoint)
    }

    // 取得目前設定
    pub fn config(&self) -> &DetectorConfig {
        &self.config
    }

    // ================================
    // 核心離題判斷函式
    // ================================

    pub async fn detect(
        &self,
        topic: &str,
        question: &str,
        answer: &str,
    ) -> Result<DetectionResult, DetectorError> {
        if topic.trim().is_empty() {
            return Err(DetectorError::EmptyInput("topic"));
        }

        if question.trim().is_empty() {
            return Err(DetectorError::EmptyInput("question"));
        }

        if answer.trim().is_empty() {
            return Err(DetectorError::EmptyInput("answer"));
        }

        let start = Instant::now();

        let request_body = json!({
            "model": self.config.model,
            "input": [
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "input_json",
                            "data": {
                                "topic": topic,
                                "question": question,
                                "answer": answer
                            }
                        }
                    ]
                }
            ],
            "questions": [
                {
                    "type": "predicate",
                    "name": "off_topic",
                    "instructions": self.config.instructions
                }
            ]
        });

        let response = self
            .client
            .post(self.endpoint.clone())
            .bearer_auth(&self.api_key)
            .json(&request_body)
            .send()
            .await?;

        let status = response.status();

        if !status.is_success() {
            let error_body = if status.as_u16() == 429 {
                read_error_body(response).await
            } else {
                None
            };

            return Err(DetectorError::from_http_status(
                status.as_u16(),
                error_body.as_deref(),
            ));
        }

        let result: DecisionResponse = response.json().await?;

        let probability = extract_probability(&result)?;

        let is_off_topic = self.config.is_off_topic(probability)?;

        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

        Ok(DetectionResult {
            probability,
            threshold: self.config.threshold,
            is_off_topic,
            latency_ms,
        })
    }
}
// ================================
// 解析 API 回傳機率
// ================================

/// 錯誤回應內容的最大讀取量：64 KiB。
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// 錯誤回應內容的最大讀取時間：100 ms。
const ERROR_BODY_TIMEOUT_MS: u64 = 100;

/// 有限制地讀取錯誤回應，不記錄原始內容。
async fn read_error_body(mut response: reqwest::Response) -> Option<Vec<u8>> {
    let result = tokio::time::timeout(
        std::time::Duration::from_millis(ERROR_BODY_TIMEOUT_MS),
        async {
            let mut body = Vec::new();

            while let Some(chunk) = response.chunk().await.ok()? {
                let remaining = MAX_ERROR_BODY_BYTES - body.len();

                if chunk.len() > remaining {
                    return None;
                }

                body.extend_from_slice(&chunk);
            }

            Some(body)
        },
    )
    .await;

    result.ok().flatten()
}

fn extract_probability(result: &DecisionResponse) -> Result<f64, DetectorError> {
    let decision = result
        .answers
        .iter()
        .find(|item| item.name == "off_topic")
        .ok_or(DetectorError::MissingDecision)?;

    if decision.answer_type != "predicate" {
        return Err(DetectorError::UnexpectedAnswerType(
            decision.answer_type.clone(),
        ));
    }

    let probability = decision
        .probability
        .ok_or(DetectorError::MissingProbability)?;

    if !(0.0..=1.0).contains(&probability) {
        return Err(DetectorError::InvalidProbability(probability));
    }

    Ok(probability)
}
// ================================
// 單元測試
// ================================

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_response(json: &str) -> DecisionResponse {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn test_valid_response() {
        let result = parse_response(
            r#"
        {
            "answers": [
                {
                    "type": "predicate",
                    "name": "off_topic",
                    "probability": 0.98
                }
            ]
        }
        "#,
        );

        assert_eq!(extract_probability(&result).unwrap(), 0.98);
    }

    #[test]
    fn test_multiple_answers() {
        let result = parse_response(
            r#"
        {
            "answers": [
                {
                    "type": "predicate",
                    "name": "other_question",
                    "probability": 0.10
                },
                {
                    "type": "predicate",
                    "name": "off_topic",
                    "probability": 0.95
                }
            ]
        }
        "#,
        );

        assert_eq!(extract_probability(&result).unwrap(), 0.95);
    }

    #[test]
    fn test_missing_decision() {
        let result = parse_response(
            r#"
        {
            "answers": []
        }
        "#,
        );

        assert!(matches!(
            extract_probability(&result),
            Err(DetectorError::MissingDecision)
        ));
    }

    #[test]
    fn test_wrong_decision_name() {
        let result = parse_response(
            r#"
        {
            "answers": [
                {
                    "type": "predicate",
                    "name": "unknown",
                    "probability": 0.50
                }
            ]
        }
        "#,
        );

        assert!(matches!(
            extract_probability(&result),
            Err(DetectorError::MissingDecision)
        ));
    }

    #[test]
    fn test_unexpected_answer_type() {
        let result = parse_response(
            r#"
        {
            "answers": [
                {
                    "type": "unexpected",
                    "name": "off_topic"
                }
            ]
        }
        "#,
        );

        assert!(matches!(
            extract_probability(&result),
            Err(DetectorError::UnexpectedAnswerType(_))
        ));
    }

    #[test]
    fn test_missing_probability() {
        let result = parse_response(
            r#"
        {
            "answers": [
                {
                    "type": "predicate",
                    "name": "off_topic"
                }
            ]
        }
        "#,
        );

        assert!(matches!(
            extract_probability(&result),
            Err(DetectorError::MissingProbability)
        ));
    }

    #[test]
    fn test_invalid_probability() {
        for probability in [-0.1, 1.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let result = DecisionResponse {
                answers: vec![DecisionAnswer {
                    answer_type: "predicate".to_string(),
                    name: "off_topic".to_string(),
                    probability: Some(probability),
                }],
            };

            assert!(matches!(
                extract_probability(&result),
                Err(DetectorError::InvalidProbability(_))
            ));
        }
    }

    #[test]
    fn test_empty_api_key() {
        let result = OffTopicDetector::new("", DetectorConfig::default());

        assert!(matches!(result, Err(DetectorError::MissingApiKey)));
    }

    #[tokio::test]
    async fn test_empty_topic() {
        let detector = OffTopicDetector::new("test-key", DetectorConfig::default()).unwrap();

        let result = detector.detect("", "Question", "Answer").await;

        assert!(matches!(result, Err(DetectorError::EmptyInput("topic"))));
    }

    #[tokio::test]
    async fn test_empty_question() {
        let detector = OffTopicDetector::new("test-key", DetectorConfig::default()).unwrap();

        let result = detector.detect("Topic", "", "Answer").await;

        assert!(matches!(result, Err(DetectorError::EmptyInput("question"))));
    }

    #[tokio::test]
    async fn test_empty_answer() {
        let detector = OffTopicDetector::new("test-key", DetectorConfig::default()).unwrap();

        let result = detector.detect("Topic", "Question", "   ").await;

        assert!(matches!(result, Err(DetectorError::EmptyInput("answer"))));
    }

    #[test]
    fn test_default_endpoint() {
        let detector = OffTopicDetector::new("test-key", DetectorConfig::default()).unwrap();

        assert_eq!(detector.endpoint.as_str(), API_URL);
    }

    #[test]
    fn test_local_endpoint() {
        let endpoint = reqwest::Url::parse("http://127.0.0.1:8080/v1/decisions").unwrap();

        let detector =
            OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint.clone())
                .unwrap();

        assert_eq!(detector.endpoint, endpoint);
        assert_eq!(detector.api_key, "test-key");
    }

    #[test]
    fn test_reject_external_endpoint() {
        let endpoint = reqwest::Url::parse("http://example.com/v1/decisions").unwrap();

        let result = OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint);

        assert!(matches!(result, Err(DetectorError::ClientConfiguration)));
    }

    #[test]
    fn test_reject_invalid_endpoint_scheme() {
        let endpoint = reqwest::Url::parse("ftp://127.0.0.1/v1/decisions").unwrap();

        let result = OffTopicDetector::with_test_endpoint(DetectorConfig::default(), endpoint);

        assert!(matches!(result, Err(DetectorError::ClientConfiguration)));
    }
}

#[cfg(test)]
mod http_tests;

#[cfg(test)]
mod http_advanced_tests;

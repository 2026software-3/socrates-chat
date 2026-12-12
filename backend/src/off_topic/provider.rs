use async_trait::async_trait;

use crate::off_topic::detector::{DetectionResult, OffTopicDetector};
use crate::off_topic::error::DetectorError;

/// 離題判斷所需的輸入資料。
pub struct OffTopicInput {
    pub topic: String,
    pub question: String,
    pub answer: String,
}

impl OffTopicInput {
    pub fn new(
        topic: impl Into<String>,
        question: impl Into<String>,
        answer: impl Into<String>,
    ) -> Self {
        Self {
            topic: topic.into(),
            question: question.into(),
            answer: answer.into(),
        }
    }
}

/// 統一的離題判斷介面。
#[async_trait]
pub trait OffTopicProvider: Send + Sync {
    async fn detect(&self, input: &OffTopicInput) -> Result<DetectionResult, DetectorError>;
}

/// 將既有 Decisions API 判斷器接入統一介面。
#[async_trait]
impl OffTopicProvider for OffTopicDetector {
    async fn detect(&self, input: &OffTopicInput) -> Result<DetectionResult, DetectorError> {
        OffTopicDetector::detect(self, &input.topic, &input.question, &input.answer).await
    }
}

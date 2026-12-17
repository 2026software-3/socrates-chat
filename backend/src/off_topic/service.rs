use std::sync::Arc;

use crate::off_topic::detector::DetectionResult;
use crate::off_topic::error::DetectorError;
use crate::off_topic::provider::{OffTopicInput, OffTopicProvider};

/// 離題判斷的執行結果。
pub enum DetectionOutcome {
    Disabled,
    OnTopic(DetectionResult),
    OffTopic(DetectionResult),
    Unavailable(DetectorError),
}

impl DetectionOutcome {
    /// 是否具有有效的離題判斷結果。
    pub fn is_checked(&self) -> bool {
        matches!(self, Self::OnTopic(_) | Self::OffTopic(_))
    }

    /// 回傳離題狀態。
    ///
    /// Some(true)：離題
    /// Some(false)：未離題
    /// None：未執行或判斷失敗
    pub fn is_off_topic(&self) -> Option<bool> {
        match self {
            Self::OnTopic(_) => Some(false),
            Self::OffTopic(_) => Some(true),
            Self::Disabled | Self::Unavailable(_) => None,
        }
    }

    /// 取得有效的判斷結果。
    pub fn result(&self) -> Option<&DetectionResult> {
        match self {
            Self::OnTopic(result) | Self::OffTopic(result) => Some(result),
            Self::Disabled | Self::Unavailable(_) => None,
        }
    }
}

/// 離題判斷服務。
pub struct OffTopicService {
    provider: Option<Arc<dyn OffTopicProvider>>,
}

impl OffTopicService {
    /// 建立未啟用的服務。
    pub fn disabled() -> Self {
        Self { provider: None }
    }

    /// 注入指定的離題判斷器。
    pub fn new(provider: Arc<dyn OffTopicProvider>) -> Self {
        Self {
            provider: Some(provider),
        }
    }

    /// 確認功能是否啟用。
    pub fn is_enabled(&self) -> bool {
        self.provider.is_some()
    }

    /// 執行離題判斷。
    pub async fn evaluate(&self, input: &OffTopicInput) -> DetectionOutcome {
        let Some(provider) = &self.provider else {
            return DetectionOutcome::Disabled;
        };

        match provider.detect(input).await {
            Ok(result) if result.is_off_topic => DetectionOutcome::OffTopic(result),
            Ok(result) => DetectionOutcome::OnTopic(result),
            Err(error) => DetectionOutcome::Unavailable(error),
        }
    }
}

impl Default for OffTopicService {
    fn default() -> Self {
        Self::disabled()
    }
}

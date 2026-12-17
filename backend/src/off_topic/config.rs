use std::time::Duration;

use crate::off_topic::error::DetectorError;

pub const API_URL: &str = "https://api.openai.com/v1/decisions";

pub const DEFAULT_MODEL: &str = "gpt-6-luna";

pub const DEFAULT_THRESHOLD: f64 = 0.50;

pub const DEFAULT_TIMEOUT_SECS: u64 = 30;

pub const DEFAULT_INSTRUCTIONS: &str = include_str!("instructions/v2.txt");

#[derive(Debug, Clone)]
pub struct DetectorConfig {
    pub model: String,
    pub threshold: f64,
    pub timeout: Duration,
    pub instructions: String,
}

impl Default for DetectorConfig {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.to_string(),
            threshold: DEFAULT_THRESHOLD,
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            instructions: DEFAULT_INSTRUCTIONS.to_string(),
        }
    }
}

impl DetectorConfig {
    pub fn validate(&self) -> Result<(), DetectorError> {
        if !(0.0..=1.0).contains(&self.threshold) {
            return Err(DetectorError::InvalidThreshold(self.threshold));
        }

        if self.instructions.trim().is_empty() {
            return Err(DetectorError::EmptyInstructions);
        }

        if self.model.trim().is_empty() {
            return Err(DetectorError::EmptyInput("model"));
        }

        Ok(())
    }

    pub fn is_off_topic(&self, probability: f64) -> Result<bool, DetectorError> {
        self.validate()?;

        if !(0.0..=1.0).contains(&probability) {
            return Err(DetectorError::InvalidProbability(probability));
        }

        Ok(probability >= self.threshold)
    }
}
// ================================
// 單元測試
// ================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = DetectorConfig::default();

        assert_eq!(config.model, "gpt-6-luna");
        assert_eq!(config.threshold, 0.50);
        assert_eq!(config.timeout.as_secs(), 30);

        assert_eq!(config.instructions, include_str!("instructions/v2.txt"));

        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_probability_below_threshold() {
        let config = DetectorConfig::default();

        assert!(!config.is_off_topic(0.49).unwrap());
        assert!(!config.is_off_topic(0.30).unwrap());
    }

    #[test]
    fn test_probability_equal_threshold() {
        let config = DetectorConfig::default();

        assert!(config.is_off_topic(0.50).unwrap());
    }

    #[test]
    fn test_probability_above_threshold() {
        let config = DetectorConfig::default();

        assert!(config.is_off_topic(0.51).unwrap());
    }

    #[test]
    fn test_probability_boundaries() {
        let config = DetectorConfig::default();

        assert!(!config.is_off_topic(0.0).unwrap());
        assert!(config.is_off_topic(1.0).unwrap());
    }

    #[test]
    fn test_threshold_boundaries() {
        let zero = DetectorConfig {
            threshold: 0.0,
            ..DetectorConfig::default()
        };

        let one = DetectorConfig {
            threshold: 1.0,
            ..DetectorConfig::default()
        };

        assert!(zero.validate().is_ok());
        assert!(one.validate().is_ok());

        assert!(zero.is_off_topic(0.0).unwrap());

        assert!(!one.is_off_topic(0.99).unwrap());
        assert!(one.is_off_topic(1.0).unwrap());
    }

    #[test]
    fn test_negative_threshold() {
        let config = DetectorConfig {
            threshold: -0.1,
            ..DetectorConfig::default()
        };

        assert!(matches!(
            config.validate(),
            Err(DetectorError::InvalidThreshold(_))
        ));
    }

    #[test]
    fn test_threshold_above_one() {
        let config = DetectorConfig {
            threshold: 1.1,
            ..DetectorConfig::default()
        };

        assert!(matches!(
            config.validate(),
            Err(DetectorError::InvalidThreshold(_))
        ));
    }

    #[test]
    fn test_non_finite_threshold() {
        for threshold in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let config = DetectorConfig {
                threshold,
                ..DetectorConfig::default()
            };

            assert!(matches!(
                config.validate(),
                Err(DetectorError::InvalidThreshold(_))
            ));
        }
    }

    #[test]
    fn test_invalid_probability() {
        let config = DetectorConfig::default();

        for probability in [-0.1, 1.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                config.is_off_topic(probability),
                Err(DetectorError::InvalidProbability(_))
            ));
        }
    }

    #[test]
    fn test_empty_instructions() {
        let config = DetectorConfig {
            instructions: "   ".to_string(),
            ..DetectorConfig::default()
        };

        assert!(matches!(
            config.validate(),
            Err(DetectorError::EmptyInstructions)
        ));
    }

    #[test]
    fn test_empty_model() {
        let config = DetectorConfig {
            model: "   ".to_string(),
            ..DetectorConfig::default()
        };

        assert!(matches!(
            config.validate(),
            Err(DetectorError::EmptyInput("model"))
        ));
    }
}

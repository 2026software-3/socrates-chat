//! ADDC v0.2 arithmetic. Defaults are experimental initial values, not trained parameters.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameters {
    pub version: String,
    pub event_weights: [f64; 6],
    pub debt_weights: [f64; 6],
    pub branch_max: f64,
    /// Explicit local experiment; absent on historical snapshots means capped axes.
    #[serde(default)]
    pub uncapped_axes: bool,
    #[serde(default)]
    pub validated_evidence_updates: bool,
    pub beta: f64,
    pub stagnation_threshold: f64,
    pub theta_p: f64,
    pub theta_d: f64,
    pub theta_h: f64,
    pub bias: f64,
    pub tau_p: f64,
    pub tau_d: f64,
    pub ready_threshold: f64,
    /// Optional hysteresis experiment; disabled by default.
    pub exit_threshold: Option<f64>,
    /// 防繞圈（staging 2026-12-10）：策略模式連續這麼多個 DEEPEN／CLARIFY 問題細化同一條線後，
    /// 下一回合提示要求換做法，且學生對這些問題的回答在 H 以 NO_PROGRESS 計（算作停滯）。
    /// 未設定時停用，舊快照序列化不變。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_limit: Option<u32>,
}

impl Default for Parameters {
    fn default() -> Self {
        Self {
            version: "addc-v0.2-initial".into(),
            event_weights: [5., 10., 15., 15., 10., 20.],
            debt_weights: [10., 10., 10., 15., 20., 5.],
            branch_max: 100.,
            uncapped_axes: false,
            validated_evidence_updates: false,
            beta: 0.65,
            stagnation_threshold: 0.8,
            theta_p: 2.,
            theta_d: 3.,
            theta_h: 4.,
            bias: -2.,
            tau_p: 40.,
            tau_d: 20.,
            ready_threshold: 0.7,
            exit_threshold: None,
            drill_limit: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Progress {
    #[default]
    NoProgress,
    MinorClarification,
    NewReason,
    ImportantClarification,
    NewCoreOrMajorBreakthrough,
}

impl Progress {
    pub fn gain(self) -> f64 {
        match self {
            Self::NoProgress => 0.,
            Self::MinorClarification => 0.25,
            Self::NewReason => 0.5,
            Self::ImportantClarification => 0.75,
            Self::NewCoreOrMajorBreakthrough => 1.,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Scores {
    pub p: f64,
    pub d: f64,
    pub h: f64,
    pub f: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidParameters;

impl Parameters {
    pub fn validate(&self) -> Result<(), InvalidParameters> {
        let positive = [self.branch_max, self.tau_p, self.tau_d];
        let nonnegative = [self.theta_p, self.theta_d, self.theta_h];
        let unit = [self.beta, self.stagnation_threshold, self.ready_threshold];
        if self.branch_max > 100.0
            || self.version.is_empty()
            || self.version.len() > 80
            || !self.bias.is_finite()
            || positive.iter().any(|x| !x.is_finite() || *x <= 0.)
            || nonnegative
                .iter()
                .chain(self.event_weights.iter())
                .chain(self.debt_weights.iter())
                .any(|x| !x.is_finite() || *x < 0.)
            || unit.iter().any(|x| !x.is_finite() || *x <= 0. || *x >= 1.)
            || self
                .exit_threshold
                .is_some_and(|x| !x.is_finite() || x <= 0. || x >= self.ready_threshold)
            || self.drill_limit.is_some_and(|n| !(2..=10).contains(&n))
        {
            return Err(InvalidParameters);
        }
        Ok(())
    }

    pub fn next_h(&self, h: f64, progress: Progress) -> Result<f64, InvalidParameters> {
        self.validate()?;
        if !h.is_finite() || !(0. ..=1.).contains(&h) {
            return Err(InvalidParameters);
        }
        Ok(self.beta * h + (1. - self.beta) * (1. - progress.gain()))
    }
}

impl Scores {
    pub fn calculate(
        p: f64,
        d: f64,
        h: f64,
        config: &Parameters,
    ) -> Result<Self, InvalidParameters> {
        config.validate()?;
        if !p.is_finite()
            || !d.is_finite()
            || !h.is_finite()
            || p < 0.
            || d < 0.
            || !(0. ..=1.).contains(&h)
        {
            return Err(InvalidParameters);
        }
        let z = config.theta_p * -(-p / config.tau_p).exp_m1()
            - config.theta_d * -(-d / config.tau_d).exp_m1()
            + config.theta_h * h
            + config.bias;
        if !z.is_finite() {
            return Err(InvalidParameters);
        }
        let f = if z >= 0. {
            1. / (1. + (-z).exp())
        } else {
            let e = z.exp();
            e / (1. + e)
        };
        Ok(Self { p, d, h, f })
    }
}

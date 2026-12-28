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
    /// 防繞圈（staging 2026-12-10）：AI 最近 drill_limit+1 題裡有 drill_limit 題問同一條線（不分策略，
    /// 中間短暫換線也算），學生回答這條線的題目在 H 以 NO_PROGRESS 計（算作停滯，含語意不明的短答），
    /// 提示要求換到別的面向或收尾。未設定時停用，舊快照序列化不變。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_limit: Option<u32>,
    /// 連續第這麼多次語意不明的回答（策略模式 input_class AMBIGUOUS）起，在 H 以 NO_PROGRESS 計。
    /// 未設定時語意不明一律不計入 H，序列化不變。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambiguous_limit: Option<u32>,
    /// 學生實質回答了上一題綁定的待答問題（債務）時，由伺服器結清，不再列入待答清單與 D，
    /// AI 也就不會回頭重問（staging 2026-12-10）。預設關閉，序列化不變。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settle_answered: bool,
    /// 可能收尾的回合加上收尾規則：先回應學生最後一句，只用學生自己說過的內容，不替學生下結論
    /// （staging 2026-12-10）。預設關閉，序列化不變。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub faithful_closing: bool,
    /// 全場新意預算（2026-12-21）：整場累積的證據權重 W 每多 novelty_tau，新進展對 H 的作用約剩 1/e，
    /// 新核心主張、解決矛盾與改寫立場也一樣打折（見 [`novelty_factor`]）。學生照樣可以開新的維度、
    /// 分數照算，只是越後面開的新線越不會把 H 拉回去，對話一定收得了尾。未設定時停用，序列化不變。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub novelty_tau: Option<f64>,
    /// 把停滯與收尾的判斷接到啟用帳本修復的對話（需求方 2026-12-28）：沒記到事件的回合，只有模型說學生
    /// 沒有新內容時才算停滯；結果只提示 AI 與學生，不自動結束。預設關閉，序列化不變。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guidance: bool,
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
            ambiguous_limit: None,
            settle_answered: false,
            faithful_closing: false,
            novelty_tau: None,
            guidance: false,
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
            || self.ambiguous_limit.is_some_and(|n| !(1..=10).contains(&n))
            || self
                .novelty_tau
                .is_some_and(|t| !t.is_finite() || !(20. ..=5000.).contains(&t))
        {
            return Err(InvalidParameters);
        }
        Ok(())
    }

    pub fn next_h(&self, h: f64, progress: Progress) -> Result<f64, InvalidParameters> {
        self.next_h_with_gain(h, progress.gain())
    }

    /// H 的更新，gain 可以是打過折的進展（見 [`saturation_factor`]）。
    pub fn next_h_with_gain(&self, h: f64, gain: f64) -> Result<f64, InvalidParameters> {
        self.validate()?;
        if !h.is_finite()
            || !(0. ..=1.).contains(&h)
            || !gain.is_finite()
            || !(0. ..=1.).contains(&gain)
        {
            return Err(InvalidParameters);
        }
        Ok(self.beta * h + (1. - self.beta) * (1. - gain))
    }
}

/// 同一條線的飽和尺度：線上自上次改寫立場後累積的 P 每多 60，新進展對 H 的作用約剩 1/e。
pub const SATURATION_TAU: f64 = 60.;

/// 一條線已挖得多深時，新內容還算多少進展：e^(−(P − 上次改寫立場時的 P)/τ)。
/// 認真但停不下來的學生在同一條線不斷補充時，H 會隨線的飽和逐漸上升而收斂。
pub fn saturation_factor(branch_p: f64, revised_at: f64) -> f64 {
    (-(branch_p - revised_at).max(0.) / SATURATION_TAU).exp()
}

/// 全場新意折扣：e^(−W/novelty_tau)，W 是到這回合之前整場累積、只增不減的證據權重
/// （之後撤回或改寫的事件也算過）。未設定 novelty_tau 時為 1。
///
/// 收斂保證：有進展的回合一定新增至少一個事件（權重至少 min(event_weights) > 0），W 只增不減，
/// 所以折扣單調趨近 0；折扣低於 1 − stagnation_threshold 之後，每回合的進展都不超過它，
/// H 依 beta 等比收斂到 stagnation_threshold 以上，伺服器就會判定可收尾。
pub fn novelty_factor(earned_weight: f64, novelty_tau: Option<f64>) -> f64 {
    novelty_tau.map_or(1., |tau| (-earned_weight.max(0.) / tau).exp())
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

use socrates_chat_backend::dialogue_scoring::{Parameters, Progress, Scores};

#[test]
fn published_arithmetic_and_four_stagnant_turns() {
    let p = Parameters::default();
    let score = Scores::calculate(80.0, 10.0, 0.6, &p).unwrap();
    let z = 2.0 * (1.0 - (-2.0_f64).exp()) - 3.0 * (1.0 - (-0.5_f64).exp()) + 0.4;
    assert!((score.f - 1.0 / (1.0 + (-z).exp())).abs() < 1e-6);
    let mut h = 0.0;
    for expected in [0.35, 0.5775, 0.725375, 0.82149375] {
        h = p.next_h(h, Progress::NoProgress).unwrap();
        assert!((h - expected).abs() < 1e-6);
    }
    assert!(h >= p.stagnation_threshold);
}

#[test]
fn invalid_parameters_and_nonfinite_scores_are_rejected() {
    let mut p = Parameters::default();
    assert!(Scores::calculate(f64::INFINITY, 0.0, 0.0, &p).is_err());
    assert!(Scores::calculate(0.0, -1.0, 0.0, &p).is_err());
    assert!(Scores::calculate(0.0, 0.0, f64::NAN, &p).is_err());
    p.beta = 1.0;
    assert!(p.validate().is_err());
    p = Parameters::default();
    p.branch_max = 101.0;
    assert!(p.validate().is_err());
    p = Parameters::default();
    p.exit_threshold = Some(0.8);
    assert!(p.validate().is_err());
}

#[test]
fn extreme_finite_inputs_have_stable_finite_outputs() {
    let p = Parameters::default();
    for (a, b) in [(0.0, 0.0), (1e300, 0.0), (0.0, 1e300)] {
        let s = Scores::calculate(a, b, 0.0, &p).unwrap();
        assert!(s.f.is_finite() && (0.0..=1.0).contains(&s.f));
    }
}

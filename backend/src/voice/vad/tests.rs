use std::{
    collections::VecDeque,
    f32::consts::PI,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use ndarray::{Array2, Array3};
use rustfft::{FftPlanner, num_complex::Complex};

use super::{
    whisper_mel::{build_whisper_mel_filters, fast_log10_pos},
    *,
};

struct ScriptedVad {
    probs: VecDeque<f32>,
}

impl ScriptedVad {
    fn new(probs: impl IntoIterator<Item = f32>) -> Self {
        Self {
            probs: probs.into_iter().collect(),
        }
    }
}

impl VadModel for ScriptedVad {
    fn speech_prob(&mut self, _chunk_512: &[f32]) -> Result<f32, String> {
        Ok(self.probs.pop_front().unwrap_or(0.0))
    }

    fn reset(&mut self) {}
}

struct ScriptedTurn {
    probs: Mutex<VecDeque<f32>>,
    calls: AtomicUsize,
}

impl ScriptedTurn {
    fn new(probs: impl IntoIterator<Item = f32>) -> Arc<Self> {
        Arc::new(Self {
            probs: Mutex::new(probs.into_iter().collect()),
            calls: AtomicUsize::new(0),
        })
    }
}

impl TurnModel for ScriptedTurn {
    fn end_prob(&self, _audio_16k: &[f32]) -> Result<f32, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(self.probs.lock().unwrap().pop_front().unwrap_or(1.0))
    }
}

#[test]
fn mel_extractor_produces_80x800_finite_features() {
    let ext = WhisperFeatureExtractor::new();
    assert_eq!(ext.mel_filters.dim(), (80, 201));
    assert!(ext.mel_filters.iter().all(|v| v.is_finite() && *v >= 0.0));

    let sine: Vec<f32> = (0..16_000)
        .map(|i| (2.0 * PI * 440.0 * (i as f32) / 16_000.0).sin() * 0.4)
        .collect();
    let feats = ext.extract(&sine);
    assert_eq!(feats.dim(), (1, 80, 800));
    assert!(feats.iter().all(|v| v.is_finite()));
    let silence = ext.extract(&[]);
    assert_eq!(silence.dim(), (1, 80, 800));
    assert!(silence.iter().all(|v| v.is_finite()));
}

#[test]
fn wav_encoder_writes_valid_16khz_mono_header() {
    let wav = encode_wav_16k_mono(&[0.0, 0.5, -0.5]);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
    assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
    assert_eq!(wav.len(), 50);
}

fn stopped(events: Vec<TurnEvent>) -> Option<(bool, Vec<f32>)> {
    events.into_iter().find_map(|e| match e {
        TurnEvent::TurnStopped { valid, audio } => Some((valid, audio)),
        _ => None,
    })
}

/// 6 塊語音（約 190 ms）接著 `silence` 塊靜音，逐塊餵進預設設定的偵測器，回傳第幾塊靜音時輪次結束。
async fn silence_chunks_until_stop(turn: Arc<ScriptedTurn>, silence: usize) -> Option<usize> {
    let mut probs = vec![0.9; 6];
    probs.extend(vec![0.1; silence]);
    let mut det = TurnDetector::new(
        Box::new(ScriptedVad::new(probs)),
        Some(turn),
        TurnDetectorConfig::default(),
    );
    for i in 0..6 + silence {
        let events = det.feed_samples(&vec![0.1f32; VAD_CHUNK]).await.unwrap();
        if stopped(events).is_some() {
            return Some(i + 1 - 6);
        }
    }
    None
}

#[tokio::test]
async fn smart_turn_commits_on_a_recheck_and_falls_back_to_max_silence() {
    let mut probs = vec![0.0; 8];
    probs.extend(vec![0.9; 6]); // speech
    probs.extend(vec![0.1; 31]); // ~1000 ms silence -> smart_check #1 (incomplete 0.2)
    probs.extend(vec![0.1; 9]); // ~1280 ms silence -> smart_check #2 (complete 0.85)
    let turn = ScriptedTurn::new([0.2, 0.85]);
    let mut det = TurnDetector::new(
        Box::new(ScriptedVad::new(probs)),
        Some(turn.clone()),
        TurnDetectorConfig::default(),
    );

    let chunk = vec![0.1f32; VAD_CHUNK * 54];
    let evs = det.feed_samples(&chunk).await.unwrap();
    assert!(matches!(evs.first(), Some(TurnEvent::SpeechStarted { .. })));
    let stopped = stopped(evs).expect("turn should stop");
    assert!(stopped.0);
    // 5 塊 pre-roll + 6 塊語音 + 40 塊靜音 = 51 * 512 樣本
    assert_eq!(stopped.1.len(), 51 * VAD_CHUNK);
    assert_eq!(turn.calls.load(Ordering::Relaxed), 2);
    assert!(!det.is_speaking());
}

/// 學生停頓想一下就被當成講完，是最常見的抱怨（原本 288 ms 就問）。
/// Smart Turn 再有把握，也要先等滿約 1000 ms 的靜音才問它。
#[tokio::test]
async fn does_not_even_ask_whether_the_turn_ended_before_1000_ms_of_silence() {
    let turn = ScriptedTurn::new([]); // 一律回答「講完了」
    assert_eq!(silence_chunks_until_stop(turn.clone(), 30).await, None);
    assert_eq!(turn.calls.load(Ordering::Relaxed), 0);
    assert_eq!(silence_chunks_until_stop(turn.clone(), 31).await, Some(31));
    assert_eq!(turn.calls.load(Ordering::Relaxed), 1);
}

/// 機率要到 0.7 才算講完：0.65 不收尾，等下一次複查的 0.75 才收尾。
#[tokio::test]
async fn only_commits_when_smart_turn_is_at_least_70_percent_sure() {
    assert_eq!(
        silence_chunks_until_stop(ScriptedTurn::new([0.65, 0.75]), 40).await,
        Some(40)
    );
    assert_eq!(
        silence_chunks_until_stop(ScriptedTurn::new([0.65, 0.65, 0.65]), 49).await,
        None
    );
}

#[tokio::test]
async fn ends_the_turn_after_the_maximum_silence_even_if_smart_turn_keeps_saying_not_yet() {
    let not_yet = || ScriptedTurn::new(vec![0.1; 20]);
    assert_eq!(silence_chunks_until_stop(not_yet(), 74).await, None);
    assert_eq!(silence_chunks_until_stop(not_yet(), 75).await, Some(75));
}

#[tokio::test]
async fn short_noise_click_is_marked_invalid_when_below_min_speech_chunks() {
    let mut probs = vec![0.9, 0.9]; // 2 chunks < 5
    probs.extend(vec![0.0; 31]);
    let mut det = TurnDetector::new(
        Box::new(ScriptedVad::new(probs)),
        None,
        TurnDetectorConfig::default(),
    );
    let evs = det.feed_samples(&vec![0.05; VAD_CHUNK * 33]).await.unwrap();
    let valid = evs
        .into_iter()
        .find_map(|e| match e {
            TurnEvent::TurnStopped { valid, .. } => Some(valid),
            _ => None,
        })
        .unwrap();
    assert!(!valid);
}

#[test]
fn fast_mel_extractor_matches_reference_dense_implementation() {
    fn reference_extract(audio: &[f32]) -> Array3<f32> {
        let mut fixed = vec![0.0f32; SMART_TURN_MAX_SAMPLES];
        if audio.len() >= SMART_TURN_MAX_SAMPLES {
            let tail = &audio[audio.len() - SMART_TURN_MAX_SAMPLES..];
            for (dst, &src) in fixed.iter_mut().zip(tail) {
                *dst = src.clamp(-1.0, 1.0);
            }
        } else {
            let offset = SMART_TURN_MAX_SAMPLES - audio.len();
            for (dst, &src) in fixed[offset..].iter_mut().zip(audio) {
                *dst = src.clamp(-1.0, 1.0);
            }
        }
        let mut padded = vec![0.0f32; SMART_TURN_MAX_SAMPLES + 400];
        for i in 0..200 {
            padded[i] = fixed[200 - i];
        }
        padded[200..200 + SMART_TURN_MAX_SAMPLES].copy_from_slice(&fixed);
        for j in 1..=200 {
            padded[200 + SMART_TURN_MAX_SAMPLES + j - 1] = fixed[SMART_TURN_MAX_SAMPLES - 1 - j];
        }
        let mel_filters = build_whisper_mel_filters(SAMPLE_RATE, 400, 80);
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(400);
        let mut hann = [0.0f32; 400];
        for (n, slot) in hann.iter_mut().enumerate() {
            let phase = 2.0 * f64::from(PI) * (n as f64) / 400.0;
            *slot = (0.5 - 0.5 * phase.cos()) as f32;
        }
        let mut power = Array2::<f32>::zeros((201, 800));
        let mut buf = vec![Complex::new(0.0f32, 0.0f32); 400];
        for frame_idx in 0..800 {
            let start = frame_idx * 160;
            let frame = &padded[start..start + 400];
            for ((slot, &sample), &win) in buf.iter_mut().zip(frame).zip(&hann) {
                *slot = Complex::new(sample * win, 0.0);
            }
            fft.process(&mut buf);
            for (k, bin) in buf.iter().take(201).enumerate() {
                power[(k, frame_idx)] = bin.norm_sqr();
            }
        }
        let mel_spec = mel_filters.dot(&power);
        let mut features = Array3::<f32>::zeros((1, 80, 800));
        let mut max_log = f32::NEG_INFINITY;
        for m in 0..80 {
            for t in 0..800 {
                let lg = mel_spec[(m, t)].max(1e-10).log10();
                if lg > max_log {
                    max_log = lg;
                }
                features[(0, m, t)] = lg;
            }
        }
        let floor = max_log - 8.0;
        for v in &mut features {
            *v = ((*v).max(floor) + 4.0) / 4.0;
        }
        features
    }

    let ext = WhisperFeatureExtractor::new();
    for len in [
        0usize, 1, 50, 200, 32_000, 127_799, 127_800, 127_900, 128_000, 144_000,
    ] {
        let audio: Vec<f32> = (0..len)
            .map(|i| ((i as f32) * 0.07).sin() * 1.2 - ((i as f32) * 0.013).cos() * 0.3)
            .collect();
        let got = ext.extract(&audio);
        let want = reference_extract(&audio);
        assert_eq!(got.dim(), want.dim());
        let mut max_diff = 0.0f32;
        for (&a, &b) in got.iter().zip(want.iter()) {
            let diff = (a - b).abs();
            if diff > max_diff {
                max_diff = diff;
            }
        }
        assert!(
            max_diff < 1e-4,
            "audio len={len} exceeded tolerance: max_diff={max_diff}"
        );
    }
}

#[test]
fn fast_log10_matches_libm_within_1e_6() {
    for exp in -10..=8 {
        for step in 1..=20 {
            let x = (step as f32 * 0.45) * 10.0_f32.powi(exp);
            let got = fast_log10_pos(x);
            let want = x.log10();
            assert!(
                (got - want).abs() < 1e-6,
                "x={x}: got={got}, want={want}, diff={}",
                (got - want).abs()
            );
        }
    }
}

#[test]
fn encode_wav_matches_reference_rounding() {
    let samples = [
        -1.5f32,
        -1.0,
        -0.5,
        -0.5 / 32768.0,
        0.0,
        0.5 / 32768.0,
        0.25,
        0.999_97,
        1.0,
        1.5,
        f32::NAN,
    ];
    let wav = encode_wav_16k_mono(&samples);
    assert_eq!(wav.len(), 44 + samples.len() * 2);
    for (idx, &s) in samples.iter().enumerate() {
        let got = i16::from_le_bytes([wav[44 + idx * 2], wav[44 + idx * 2 + 1]]);
        let want = (s.clamp(-1.0, 1.0 - 1.0 / 32768.0) * 32768.0).round() as i16;
        assert_eq!(got, want, "sample[{idx}]={s}");
    }
}

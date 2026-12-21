//! 純 Rust 語音偵測與輪次結束判斷（Silero VAD + Smart Turn v3.2 via `pykeio/ort`），
//! 以及僅在記憶體中組裝的 16 kHz WAV 編碼（不寫入磁碟，S-05.4）。

use std::{
    collections::VecDeque,
    f32::consts::PI,
    path::Path,
    sync::{Arc, Mutex},
};

use ndarray::{Array0, Array2, Array3, ArrayView3};
use ort::{
    environment::Environment,
    session::{Session, builder::GraphOptimizationLevel},
    value::TensorRef,
};
use rustfft::{Fft, FftPlanner, num_complex::Complex};

pub const SAMPLE_RATE: usize = 16_000;
pub const VAD_CHUNK: usize = 512;
pub const VAD_CONTEXT: usize = 64;
pub const SMART_TURN_MAX_SAMPLES: usize = SAMPLE_RATE * 8;
/// 單輪錄音上限 60 秒（S-05.2），避免異常靜音一直佔用記憶體。
pub const MAX_UTTERANCE_SAMPLES: usize = SAMPLE_RATE * 60;

/// 語音活動偵測模型介面（測試時可替換為假實作，不需 ONNX 模型檔）。
pub trait VadModel: Send {
    fn speech_prob(&mut self, chunk_512: &[f32]) -> Result<f32, String>;
    fn reset(&mut self);
}

/// 輪次結束判斷模型介面（測試時可替換為假實作）。
pub trait TurnModel: Send + Sync {
    /// 回傳使用者是否已說完這輪的機率 `[0.0, 1.0]`。
    fn end_prob(&self, audio_16k: &[f32]) -> Result<f32, String>;
}

/// 載入 ONNX Runtime 動態函式庫。若未指定路徑，由 `ORT_DYLIB_PATH` 或系統預設路徑尋找。
pub fn init_ort_environment(dylib_path: Option<&str>) -> Result<Environment, String> {
    let builder = match dylib_path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) => ort::init_from(Path::new(path)).map_err(|e| format!("{e}"))?,
        None => ort::init(),
    };
    builder.build().map_err(|e| format!("{e}"))
}

/// 共用的 Silero VAD v5 session 工廠：權重只載入一次，每場對話只持有輕量 RNN 狀態張量。
#[derive(Clone)]
pub struct OrtSileroVadFactory {
    session: Arc<Mutex<Session>>,
}

impl OrtSileroVadFactory {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, String> {
        let sess = Session::builder(env)
            .map_err(|e| format!("{e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("{e}"))?
            .with_intra_threads(threads)
            .map_err(|e| format!("{e}"))?
            .with_inter_threads(1)
            .map_err(|e| format!("{e}"))?
            .commit_from_file(model_path)
            .map_err(|e| format!("{e}"))?;
        Ok(Self {
            session: Arc::new(Mutex::new(sess)),
        })
    }

    pub fn new_stream(&self) -> OrtSileroVadStream {
        OrtSileroVadStream {
            session: self.session.clone(),
            state: Array3::zeros((2, 1, 128)),
            context: [0.0; VAD_CONTEXT],
            input_arr: Array2::zeros((1, VAD_CONTEXT + VAD_CHUNK)),
            sr: Array0::from_elem((), SAMPLE_RATE as i64),
        }
    }
}

pub struct OrtSileroVadStream {
    session: Arc<Mutex<Session>>,
    state: Array3<f32>,
    context: [f32; VAD_CONTEXT],
    input_arr: Array2<f32>,
    sr: Array0<i64>,
}

impl VadModel for OrtSileroVadStream {
    fn speech_prob(&mut self, chunk_512: &[f32]) -> Result<f32, String> {
        if chunk_512.len() != VAD_CHUNK {
            return Err(format!(
                "expected {VAD_CHUNK} samples, got {}",
                chunk_512.len()
            ));
        }
        let input_slice = self
            .input_arr
            .as_slice_mut()
            .ok_or_else(|| "VAD input buffer not contiguous".to_string())?;
        input_slice[..VAD_CONTEXT].copy_from_slice(&self.context);
        input_slice[VAD_CONTEXT..].copy_from_slice(chunk_512);

        let prob = {
            let mut guard = self
                .session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let outputs = guard
                .run(ort::inputs![
                    "input" => TensorRef::from_array_view(&self.input_arr).map_err(|e| format!("{e}"))?,
                    "state" => TensorRef::from_array_view(&self.state).map_err(|e| format!("{e}"))?,
                    "sr" => TensorRef::from_array_view(&self.sr).map_err(|e| format!("{e}"))?,
                ])
                .map_err(|e| format!("{e}"))?;
            let out_prob = outputs[0]
                .try_extract_array::<f32>()
                .map_err(|e| format!("{e}"))?;
            let prob = *out_prob
                .as_slice()
                .and_then(|s| s.first())
                .ok_or_else(|| "missing VAD probability output".to_string())?;
            let next_state = outputs[1]
                .try_extract_array::<f32>()
                .map_err(|e| format!("{e}"))?;
            if let (Some(src), Some(dst)) = (next_state.as_slice(), self.state.as_slice_mut())
                && src.len() == dst.len()
            {
                dst.copy_from_slice(src);
            } else {
                self.state = next_state
                    .to_owned()
                    .into_dimensionality::<ndarray::Ix3>()
                    .map_err(|e| format!("{e}"))?;
            }
            prob
        };

        self.context
            .copy_from_slice(&chunk_512[VAD_CHUNK - VAD_CONTEXT..]);
        Ok(prob)
    }

    fn reset(&mut self) {
        self.state.fill(0.0);
        self.context.fill(0.0);
    }
}

struct SparseMelBand {
    start: usize,
    weights: Box<[f32]>,
}

/// 針對正有限浮點數（`x >= 1e-10`）的無分支 IEEE-754 `log10(x)` 快速近似：
/// 將尾數歸一化至 `[sqrt(0.5), sqrt(2))` 後以 4 項 `atanh` 級數計算（最大誤差 `< 1e-6`），
/// 消除 64,000 次 libm `log10f` 呼叫並讓 LLVM 可自動向量化。
#[inline]
fn fast_log10_pos(x: f32) -> f32 {
    const SQRT_HALF_BITS: u32 = 0x3f35_04f3; // sqrt(0.5)
    const LOG10_2: f32 = std::f32::consts::LOG10_2;
    const TWO_LOG10_E: f32 = 2.0 * std::f32::consts::LOG10_E;

    let bits = x.to_bits().wrapping_sub(SQRT_HALF_BITS);
    let exp = ((bits as i32) >> 23) as f32;
    let mant = f32::from_bits((bits & 0x007f_ffff) + SQRT_HALF_BITS);
    let t = (mant - 1.0) / (mant + 1.0);
    let t2 = t * t;
    let poly = 1.0 + t2 * (1.0 / 3.0 + t2 * (1.0 / 5.0 + t2 * (1.0 / 7.0)));
    exp * LOG10_2 + t * poly * TWO_LOG10_E
}

/// Whisper Slaney 80×201 mel filterbank + 400-pt FFT 特徵萃取，供 Smart Turn v3.2 ONNX 使用。
///
/// 實作優化（與標準 dense 實作數值等價至 float32 誤差 < 1e-5）：
/// 1. 稀疏 CSR mel filterbank（濾除 ~97% 的零權重）；
/// 2. 兩幀實數打包進單次 400-pt 複數 FFT（FFT 次數減半）並共用 scratch 緩衝區；
/// 3. 短音訊左側補零幀直接填入 `log10(1e-10)`，不對純零訊號跑 FFT；
/// 4. 消除 `fixed`/`padded`/`power`/`mel_spec` 共 ~2.1 MB 的每呼叫堆積配置。
pub struct WhisperFeatureExtractor {
    #[cfg(test)]
    mel_filters: Array2<f32>,
    sparse_mel: Box<[SparseMelBand]>,
    hann_window: [f32; 400],
    fft: Arc<dyn Fft<f32>>,
    fft_scratch_len: usize,
}

impl Default for WhisperFeatureExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl WhisperFeatureExtractor {
    pub fn new() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(400);
        let fft_scratch_len = fft.get_inplace_scratch_len();
        let mut hann_window = [0.0f32; 400];
        for (n, slot) in hann_window.iter_mut().enumerate() {
            // 對齊 np.hanning(401)[:-1]
            let phase = 2.0 * f64::from(PI) * (n as f64) / 400.0;
            *slot = (0.5 - 0.5 * phase.cos()) as f32;
        }
        let dense = build_whisper_mel_filters(SAMPLE_RATE, 400, 80);
        let mut sparse_mel = Vec::with_capacity(80);
        for m in 0..80 {
            let row = dense.row(m);
            let mut first = 0usize;
            while first < row.len() && row[first] == 0.0 {
                first += 1;
            }
            let mut last = row.len();
            while last > first && row[last - 1] == 0.0 {
                last -= 1;
            }
            let weights: Vec<f32> = (first..last).map(|k| row[k]).collect();
            sparse_mel.push(SparseMelBand {
                start: first,
                weights: weights.into_boxed_slice(),
            });
        }
        Self {
            #[cfg(test)]
            mel_filters: dense,
            sparse_mel: sparse_mel.into_boxed_slice(),
            hann_window,
            fft,
            fft_scratch_len,
        }
    }

    pub fn extract(&self, audio: &[f32]) -> Array3<f32> {
        const N_FRAMES: usize = 800;
        const N_FFT: usize = 400;
        const N_BINS: usize = 201;
        const N_MELS: usize = 80;
        const ZERO_LOG: f32 = -10.0; // (1e-10_f32).log10()

        let (src, offset) = if audio.len() >= SMART_TURN_MAX_SAMPLES {
            (&audio[audio.len() - SMART_TURN_MAX_SAMPLES..], 0usize)
        } else {
            (audio, SMART_TURN_MAX_SAMPLES - audio.len())
        };

        // 虛擬索引（等同於 clamp(-1, 1) 後雙端 200 點反射填補）
        #[inline]
        fn padded_sample(src: &[f32], offset: usize, p: usize) -> f32 {
            let fixed_idx = if p < 200 {
                200 - p
            } else if p < 200 + SMART_TURN_MAX_SAMPLES {
                p - 200
            } else {
                // j = p - (200 + SMART_TURN_MAX_SAMPLES) + 1 => SMART_TURN_MAX_SAMPLES - 1 - j
                2 * SMART_TURN_MAX_SAMPLES + 198 - p
            };
            if fixed_idx < offset {
                0.0
            } else {
                src[fixed_idx - offset].clamp(-1.0, 1.0)
            }
        }

        // offset > 200 時，padded[0 .. 200 + offset] 全為 0；凡 t*160 + 400 <= 200 + offset 的幀皆全零。
        let first_active = if offset > 200 {
            ((offset - 200) / 160).min(N_FRAMES)
        } else {
            0
        };

        let mut features_vec = vec![ZERO_LOG; N_MELS * N_FRAMES];
        let mut max_log = if first_active > 0 {
            ZERO_LOG
        } else {
            f32::NEG_INFINITY
        };

        let mut buf = [Complex::new(0.0f32, 0.0f32); N_FFT];
        let mut scratch = vec![Complex::new(0.0f32, 0.0f32); self.fft_scratch_len];
        let mut power_a = [0.0f32; N_BINS];
        let mut power_b = [0.0f32; N_BINS];
        let mut mel_a = [0.0f32; N_MELS];
        let mut mel_b = [0.0f32; N_MELS];

        let mut t = first_active;
        while t + 1 < N_FRAMES {
            let start_a = t * 160;
            let start_b = (t + 1) * 160;
            // 快速路徑：兩幀皆完全落在無反射的中央區間且無前導零
            if start_a >= 200 + offset && start_b + N_FFT <= 200 + SMART_TURN_MAX_SAMPLES {
                let sa = &src[start_a - 200 - offset..start_a - 200 - offset + N_FFT];
                let sb = &src[start_b - 200 - offset..start_b - 200 - offset + N_FFT];
                for (((slot, &w), &a), &b) in buf.iter_mut().zip(&self.hann_window).zip(sa).zip(sb)
                {
                    *slot = Complex::new(a.clamp(-1.0, 1.0) * w, b.clamp(-1.0, 1.0) * w);
                }
            } else {
                for (n, (slot, &w)) in buf.iter_mut().zip(&self.hann_window).enumerate() {
                    let a = padded_sample(src, offset, start_a + n) * w;
                    let b = padded_sample(src, offset, start_b + n) * w;
                    *slot = Complex::new(a, b);
                }
            }

            self.fft.process_with_scratch(&mut buf, &mut scratch);

            // 由單次複數 FFT 的共軛對稱還原兩幀各自的功率譜
            power_a[0] = buf[0].re * buf[0].re;
            power_b[0] = buf[0].im * buf[0].im;
            power_a[N_FFT / 2] = buf[N_FFT / 2].re * buf[N_FFT / 2].re;
            power_b[N_FFT / 2] = buf[N_FFT / 2].im * buf[N_FFT / 2].im;
            for k in 1..(N_FFT / 2) {
                let u = buf[k];
                let v = buf[N_FFT - k];
                let ar = u.re + v.re;
                let ai = u.im - v.im;
                let br = u.im + v.im;
                let bi = v.re - u.re;
                power_a[k] = 0.25 * (ar * ar + ai * ai);
                power_b[k] = 0.25 * (br * br + bi * bi);
            }

            for ((band, out_a), out_b) in self.sparse_mel.iter().zip(&mut mel_a).zip(&mut mel_b) {
                let pa = &power_a[band.start..band.start + band.weights.len()];
                let pb = &power_b[band.start..band.start + band.weights.len()];
                let mut acc_a = 0.0f32;
                let mut acc_b = 0.0f32;
                for ((&w, &va), &vb) in band.weights.iter().zip(pa).zip(pb) {
                    acc_a += w * va;
                    acc_b += w * vb;
                }
                *out_a = acc_a.max(1e-10);
                *out_b = acc_b.max(1e-10);
            }
            for v in &mut mel_a {
                *v = fast_log10_pos(*v);
            }
            for v in &mut mel_b {
                *v = fast_log10_pos(*v);
            }
            for m in 0..N_MELS {
                let lg_a = mel_a[m];
                let lg_b = mel_b[m];
                if lg_a > max_log {
                    max_log = lg_a;
                }
                if lg_b > max_log {
                    max_log = lg_b;
                }
                let base = m * N_FRAMES;
                features_vec[base + t] = lg_a;
                features_vec[base + t + 1] = lg_b;
            }
            t += 2;
        }

        if t < N_FRAMES {
            let start_a = t * 160;
            for (n, (slot, &w)) in buf.iter_mut().zip(&self.hann_window).enumerate() {
                *slot = Complex::new(padded_sample(src, offset, start_a + n) * w, 0.0);
            }
            self.fft.process_with_scratch(&mut buf, &mut scratch);
            for k in 0..N_BINS {
                power_a[k] = buf[k].norm_sqr();
            }
            for (band, out_a) in self.sparse_mel.iter().zip(&mut mel_a) {
                let pa = &power_a[band.start..band.start + band.weights.len()];
                let mut acc = 0.0f32;
                for (&w, &va) in band.weights.iter().zip(pa) {
                    acc += w * va;
                }
                *out_a = acc.max(1e-10);
            }
            for (m, &val) in mel_a.iter().enumerate() {
                let lg = fast_log10_pos(val);
                if lg > max_log {
                    max_log = lg;
                }
                features_vec[m * N_FRAMES + t] = lg;
            }
        }

        let floor = max_log - 8.0;
        for v in &mut features_vec {
            *v = (v.max(floor) + 4.0) * 0.25;
        }
        Array3::from_shape_vec((1, N_MELS, N_FRAMES), features_vec)
            .expect("fixed 1x80x800 feature buffer shape")
    }
}

fn build_whisper_mel_filters(sr: usize, n_fft: usize, n_mels: usize) -> Array2<f32> {
    let n_freqs = n_fft / 2 + 1;
    let fft_freqs: Vec<f64> = (0..n_freqs)
        .map(|k| (k as f64) * (sr as f64 / n_fft as f64))
        .collect();

    let n_edges = n_mels + 2;
    let max_mel = 45.245_640_471_924_965_f64;
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let log_step = 6.4_f64.ln() / 27.0;

    let freqs: Vec<f64> = (0..n_edges)
        .map(|i| {
            let mel = max_mel * (i as f64) / ((n_edges - 1) as f64);
            if mel >= min_log_mel {
                min_log_hz * (log_step * (mel - min_log_mel)).exp()
            } else {
                mel * f_sp
            }
        })
        .collect();

    let mut weights = Array2::<f32>::zeros((n_mels, n_freqs));
    for m in 0..n_mels {
        let left = freqs[m];
        let center = freqs[m + 1];
        let right = freqs[m + 2];
        let slaney = 2.0 / (right - left);
        let d_left = center - left;
        let d_right = right - center;
        for (k, &f) in fft_freqs.iter().enumerate() {
            let lower = (f - left) / d_left;
            let upper = (right - f) / d_right;
            let w = lower.min(upper).max(0.0) * slaney;
            weights[(m, k)] = w as f32;
        }
    }
    weights
}

pub struct OrtSmartTurn {
    session: Mutex<Session>,
    extractor: WhisperFeatureExtractor,
}

impl OrtSmartTurn {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, String> {
        let sess = Session::builder(env)
            .map_err(|e| format!("{e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| format!("{e}"))?
            .with_intra_threads(threads)
            .map_err(|e| format!("{e}"))?
            .with_inter_threads(1)
            .map_err(|e| format!("{e}"))?
            .commit_from_file(model_path)
            .map_err(|e| format!("{e}"))?;
        Ok(Self {
            session: Mutex::new(sess),
            extractor: WhisperFeatureExtractor::new(),
        })
    }

    pub fn predict_view(&self, feats: ArrayView3<'_, f32>) -> Result<f32, String> {
        let mut guard = self
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let outputs = guard
            .run(ort::inputs![
                "input_features" => TensorRef::from_array_view(feats).map_err(|e| format!("{e}"))?,
            ])
            .map_err(|e| format!("{e}"))?;
        let arr = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| format!("{e}"))?;
        // smart-turn-v3.2-cpu.onnx 已經內含 Sigmoid，直接輸出 [0, 1] 機率。
        arr.as_slice()
            .and_then(|s| s.first().copied())
            .ok_or_else(|| "missing Smart Turn probability output".to_string())
    }
}

impl TurnModel for OrtSmartTurn {
    fn end_prob(&self, audio_16k: &[f32]) -> Result<f32, String> {
        let feats = self.extractor.extract(audio_16k);
        self.predict_view(feats.view())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TurnEvent {
    SpeechStarted { vad_prob: f32 },
    TurnStopped { valid: bool, audio: Vec<f32> },
}

#[derive(Debug, Clone, Copy)]
pub struct TurnDetectorConfig {
    pub vad_threshold: f32,
    pub vad_neg_threshold: f32,
    pub pre_speech_chunks: usize,
    pub min_speech_chunks: usize,
    pub smart_turn_threshold: f32,
    pub smart_check_chunks: usize,
    pub smart_recheck_chunks: usize,
    pub max_silence_chunks: usize,
    pub fixed_silence_chunks: usize,
}

impl Default for TurnDetectorConfig {
    fn default() -> Self {
        Self {
            vad_threshold: 0.5,
            vad_neg_threshold: 0.35,
            pre_speech_chunks: 6,
            // 約 96 ms：短答（「對」「嗯」）也要送辨識，沒有內容的雜音由辨識的空結果擋掉
            // （瀏覽器會收到 `socrates.turn.discarded`），不在這裡先丟掉學生真正說的話。
            min_speech_chunks: 3,
            smart_turn_threshold: 0.7,
            smart_check_chunks: 31,   // ~1000 ms
            smart_recheck_chunks: 9,  // ~288 ms
            max_silence_chunks: 75,   // ~2400 ms，Smart Turn 一直說還沒講完也收尾
            fixed_silence_chunks: 31, // ~1000 ms（沒載入 Smart Turn 時）
        }
    }
}

/// 結合 Silero VAD 遲滯偵測與 Smart Turn v3（或固定靜音門檻）的輪次狀態機。
pub struct TurnDetector {
    vad: Box<dyn VadModel>,
    turn_model: Option<Arc<dyn TurnModel>>,
    cfg: TurnDetectorConfig,
    remainder: Vec<f32>,
    pre_roll: VecDeque<[f32; VAD_CHUNK]>,
    is_speech_active: bool,
    in_turn: bool,
    speech_chunks: usize,
    silence_chunks: usize,
    next_smart_check: usize,
    turn_samples: Vec<f32>,
}

impl TurnDetector {
    pub fn new(
        vad: Box<dyn VadModel>,
        turn_model: Option<Arc<dyn TurnModel>>,
        cfg: TurnDetectorConfig,
    ) -> Self {
        Self {
            vad,
            turn_model,
            cfg,
            remainder: Vec::new(),
            pre_roll: VecDeque::with_capacity(cfg.pre_speech_chunks),
            is_speech_active: false,
            in_turn: false,
            speech_chunks: 0,
            silence_chunks: 0,
            next_smart_check: cfg.smart_check_chunks,
            turn_samples: Vec::new(),
        }
    }

    pub fn is_speaking(&self) -> bool {
        self.in_turn
    }

    pub async fn feed_pcm16_le(&mut self, pcm_le: &[u8]) -> Result<Vec<TurnEvent>, String> {
        const INV_32768: f32 = 1.0 / 32768.0;
        self.remainder.reserve(pcm_le.len() / 2);
        for &pair in pcm_le.as_chunks::<2>().0 {
            let s = i16::from_le_bytes(pair);
            self.remainder.push(f32::from(s) * INV_32768);
        }
        self.process_remainder().await
    }

    pub async fn feed_samples(&mut self, samples: &[f32]) -> Result<Vec<TurnEvent>, String> {
        self.remainder.extend_from_slice(samples);
        self.process_remainder().await
    }

    async fn process_remainder(&mut self) -> Result<Vec<TurnEvent>, String> {
        let mut events = Vec::new();
        let mut offset = 0usize;

        while offset + VAD_CHUNK <= self.remainder.len() {
            let chunk_end = offset + VAD_CHUNK;
            let prob = self.vad.speech_prob(&self.remainder[offset..chunk_end])?;
            if self.is_speech_active {
                if prob < self.cfg.vad_neg_threshold {
                    self.is_speech_active = false;
                }
            } else if prob >= self.cfg.vad_threshold {
                self.is_speech_active = true;
            }

            if !self.in_turn {
                let mut fixed = [0.0f32; VAD_CHUNK];
                fixed.copy_from_slice(&self.remainder[offset..chunk_end]);
                if self.pre_roll.len() == self.cfg.pre_speech_chunks {
                    self.pre_roll.pop_front();
                }
                self.pre_roll.push_back(fixed);
                if self.is_speech_active {
                    self.in_turn = true;
                    self.speech_chunks = 1;
                    self.silence_chunks = 0;
                    self.next_smart_check = self.cfg.smart_check_chunks;
                    self.turn_samples.clear();
                    for pre in self.pre_roll.drain(..) {
                        self.turn_samples.extend_from_slice(&pre);
                    }
                    events.push(TurnEvent::SpeechStarted { vad_prob: prob });
                }
            } else {
                self.turn_samples
                    .extend_from_slice(&self.remainder[offset..chunk_end]);
                if self.turn_samples.len() >= MAX_UTTERANCE_SAMPLES {
                    events.push(self.emit_turn_stopped());
                    offset = chunk_end;
                    continue;
                }
                if self.is_speech_active {
                    self.speech_chunks += 1;
                    self.silence_chunks = 0;
                    self.next_smart_check = self.cfg.smart_check_chunks;
                } else {
                    self.silence_chunks += 1;
                    if let Some(turn_model) = &self.turn_model {
                        if self.silence_chunks >= self.cfg.max_silence_chunks {
                            events.push(self.emit_turn_stopped());
                        } else if self.speech_chunks >= self.cfg.min_speech_chunks
                            && self.silence_chunks >= self.next_smart_check
                        {
                            let audio_tail_start = self
                                .turn_samples
                                .len()
                                .saturating_sub(SMART_TURN_MAX_SAMPLES);
                            let snippet = self.turn_samples[audio_tail_start..].to_vec();
                            let model = turn_model.clone();
                            let prob =
                                tokio::task::spawn_blocking(move || model.end_prob(&snippet))
                                    .await
                                    .map_err(|e| format!("smart turn worker failed: {e}"))??;
                            if prob >= self.cfg.smart_turn_threshold {
                                events.push(self.emit_turn_stopped());
                            } else {
                                self.next_smart_check += self.cfg.smart_recheck_chunks;
                            }
                        }
                    } else if self.silence_chunks >= self.cfg.fixed_silence_chunks {
                        events.push(self.emit_turn_stopped());
                    }
                }
            }
            offset = chunk_end;
        }

        if offset > 0 {
            if offset == self.remainder.len() {
                self.remainder.clear();
            } else {
                self.remainder.drain(..offset);
            }
        }
        Ok(events)
    }

    fn emit_turn_stopped(&mut self) -> TurnEvent {
        let valid = self.speech_chunks >= self.cfg.min_speech_chunks;
        let audio = std::mem::take(&mut self.turn_samples);
        self.in_turn = false;
        self.is_speech_active = false;
        self.speech_chunks = 0;
        self.silence_chunks = 0;
        self.pre_roll.clear();
        self.vad.reset();
        TurnEvent::TurnStopped { valid, audio }
    }
}

/// 僅在記憶體中組裝 16 kHz 單聲道 16-bit PCM WAV，用於送交 HTTP Whisper 服務。
pub fn encode_wav_16k_mono(samples: &[f32]) -> Vec<u8> {
    const MAX_SAMPLE: f32 = 1.0 - 1.0 / 32768.0;
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36_u32.saturating_add(data_bytes);
    let mut out = vec![0u8; 44 + samples.len() * 2];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    out[8..12].copy_from_slice(b"WAVE");
    out[12..16].copy_from_slice(b"fmt ");
    out[16..20].copy_from_slice(&16_u32.to_le_bytes()); // PCM fmt chunk size
    out[20..22].copy_from_slice(&1_u16.to_le_bytes()); // PCM format
    out[22..24].copy_from_slice(&1_u16.to_le_bytes()); // mono
    out[24..28].copy_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    out[28..32].copy_from_slice(&((SAMPLE_RATE * 2) as u32).to_le_bytes()); // byte rate
    out[32..34].copy_from_slice(&2_u16.to_le_bytes()); // block align
    out[34..36].copy_from_slice(&16_u16.to_le_bytes()); // bits per sample
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    for (dst, &s) in out[44..].as_chunks_mut::<2>().0.iter_mut().zip(samples) {
        let scaled = s.clamp(-1.0, MAX_SAMPLE) * 32768.0;
        let rounded = if scaled >= 0.0 {
            (scaled + 0.5) as i32
        } else {
            (scaled - 0.5) as i32
        };
        let clamped = rounded.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        *dst = clamped.to_le_bytes();
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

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
                padded[200 + SMART_TURN_MAX_SAMPLES + j - 1] =
                    fixed[SMART_TURN_MAX_SAMPLES - 1 - j];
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
}

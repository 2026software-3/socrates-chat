use std::{f32::consts::PI, sync::Arc};

use ndarray::{Array2, Array3};
use rustfft::{Fft, FftPlanner, num_complex::Complex};

use super::{SAMPLE_RATE, SMART_TURN_MAX_SAMPLES};

struct SparseMelBand {
    start: usize,
    weights: Box<[f32]>,
}

/// 針對正有限浮點數（`x >= 1e-10`）的無分支 IEEE-754 `log10(x)` 快速近似：
/// 將尾數歸一化至 `[sqrt(0.5), sqrt(2))` 後以 4 項 `atanh` 級數計算（最大誤差 `< 1e-6`），
/// 消除 64,000 次 libm `log10f` 呼叫並讓 LLVM 可自動向量化。
#[inline]
pub(super) fn fast_log10_pos(x: f32) -> f32 {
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
    pub(super) mel_filters: Array2<f32>,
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

pub(super) fn build_whisper_mel_filters(sr: usize, n_fft: usize, n_mels: usize) -> Array2<f32> {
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

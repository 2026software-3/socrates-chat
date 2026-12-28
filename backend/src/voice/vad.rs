//! 純 Rust 語音偵測與輪次結束判斷（Silero VAD + Smart Turn v3.2 via `pykeio/ort`），
//! 以及僅在記憶體中組裝的 16 kHz WAV 編碼（不寫入磁碟，S-05.4）。

mod detector;
mod silero;
mod smart_turn;
#[cfg(test)]
mod tests;
mod whisper_mel;

use std::path::Path;

use ort::{
    environment::Environment,
    session::{Session, builder::GraphOptimizationLevel},
};

pub use detector::{TurnDetector, TurnDetectorConfig, TurnEvent};
pub use silero::{OrtSileroVadFactory, OrtSileroVadStream};
pub use smart_turn::OrtSmartTurn;
pub use whisper_mel::WhisperFeatureExtractor;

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

pub(super) fn load_ort_session(
    env: &Environment,
    model_path: &Path,
    threads: usize,
) -> Result<Session, String> {
    Session::builder(env)
        .map_err(|e| format!("{e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("{e}"))?
        .with_intra_threads(threads)
        .map_err(|e| format!("{e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("{e}"))?
        .commit_from_file(model_path)
        .map_err(|e| format!("{e}"))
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

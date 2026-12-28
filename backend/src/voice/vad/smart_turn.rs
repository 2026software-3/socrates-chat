use std::{path::Path, sync::Mutex};

use ndarray::ArrayView3;
use ort::{environment::Environment, session::Session, value::TensorRef};

use crate::mutex::lock;

use super::{TurnModel, WhisperFeatureExtractor, load_ort_session};

pub struct OrtSmartTurn {
    session: Mutex<Session>,
    extractor: WhisperFeatureExtractor,
}

impl OrtSmartTurn {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, String> {
        let sess = load_ort_session(env, model_path, threads)?;
        Ok(Self {
            session: Mutex::new(sess),
            extractor: WhisperFeatureExtractor::new(),
        })
    }

    pub fn predict_view(&self, feats: ArrayView3<'_, f32>) -> Result<f32, String> {
        let mut guard = lock(&self.session);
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

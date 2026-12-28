use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use ndarray::{Array0, Array2, Array3};
use ort::{environment::Environment, session::Session, value::TensorRef};

use crate::mutex::lock;

use super::{SAMPLE_RATE, VAD_CHUNK, VAD_CONTEXT, VadModel, load_ort_session};

/// 共用的 Silero VAD v5 session 工廠：權重只載入一次，每場對話只持有輕量 RNN 狀態張量。
#[derive(Clone)]
pub struct OrtSileroVadFactory {
    session: Arc<Mutex<Session>>,
}

impl OrtSileroVadFactory {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, String> {
        let sess = load_ort_session(env, model_path, threads)?;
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
            let mut guard = lock(&self.session);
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

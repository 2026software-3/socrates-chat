use std::{collections::VecDeque, sync::Arc};

use super::{MAX_UTTERANCE_SAMPLES, SMART_TURN_MAX_SAMPLES, TurnModel, VAD_CHUNK, VadModel};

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
            let mut chunk = [0.0f32; VAD_CHUNK];
            chunk.copy_from_slice(&self.remainder[offset..chunk_end]);
            let prob = self.vad.speech_prob(&chunk)?;
            if self.is_speech_active {
                if prob < self.cfg.vad_neg_threshold {
                    self.is_speech_active = false;
                }
            } else if prob >= self.cfg.vad_threshold {
                self.is_speech_active = true;
            }

            if !self.in_turn {
                if let Some(ev) = self.handle_pre_turn_chunk(chunk, prob) {
                    events.push(ev);
                }
            } else if let Some(ev) = self.handle_in_turn_chunk(&chunk).await? {
                events.push(ev);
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

    fn handle_pre_turn_chunk(&mut self, chunk: [f32; VAD_CHUNK], prob: f32) -> Option<TurnEvent> {
        if self.pre_roll.len() == self.cfg.pre_speech_chunks {
            self.pre_roll.pop_front();
        }
        self.pre_roll.push_back(chunk);
        if !self.is_speech_active {
            return None;
        }
        self.in_turn = true;
        self.speech_chunks = 1;
        self.silence_chunks = 0;
        self.next_smart_check = self.cfg.smart_check_chunks;
        self.turn_samples.clear();
        for pre in self.pre_roll.drain(..) {
            self.turn_samples.extend_from_slice(&pre);
        }
        Some(TurnEvent::SpeechStarted { vad_prob: prob })
    }

    async fn handle_in_turn_chunk(
        &mut self,
        chunk: &[f32; VAD_CHUNK],
    ) -> Result<Option<TurnEvent>, String> {
        self.turn_samples.extend_from_slice(chunk);
        if self.turn_samples.len() >= MAX_UTTERANCE_SAMPLES {
            return Ok(Some(self.emit_turn_stopped()));
        }
        if self.is_speech_active {
            self.speech_chunks += 1;
            self.silence_chunks = 0;
            self.next_smart_check = self.cfg.smart_check_chunks;
            return Ok(None);
        }
        self.silence_chunks += 1;
        if let Some(turn_model) = self.turn_model.clone() {
            if self.silence_chunks >= self.cfg.max_silence_chunks {
                return Ok(Some(self.emit_turn_stopped()));
            }
            if self.speech_chunks >= self.cfg.min_speech_chunks
                && self.silence_chunks >= self.next_smart_check
            {
                return self.check_smart_turn(turn_model).await;
            }
        } else if self.silence_chunks >= self.cfg.fixed_silence_chunks {
            return Ok(Some(self.emit_turn_stopped()));
        }
        Ok(None)
    }

    async fn check_smart_turn(
        &mut self,
        turn_model: Arc<dyn TurnModel>,
    ) -> Result<Option<TurnEvent>, String> {
        let audio_tail_start = self
            .turn_samples
            .len()
            .saturating_sub(SMART_TURN_MAX_SAMPLES);
        let snippet = self.turn_samples[audio_tail_start..].to_vec();
        let prob = tokio::task::spawn_blocking(move || turn_model.end_prob(&snippet))
            .await
            .map_err(|e| format!("smart turn worker failed: {e}"))??;
        if prob >= self.cfg.smart_turn_threshold {
            Ok(Some(self.emit_turn_stopped()))
        } else {
            self.next_smart_check += self.cfg.smart_recheck_chunks;
            Ok(None)
        }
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

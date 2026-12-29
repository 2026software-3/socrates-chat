use uuid::Uuid;

use crate::{AppState, chat::reply::save_heard};

pub(super) fn event_kind(event: &serde_json::Value) -> Option<&str> {
    event["type"].as_str()
}

/// cascade 的事件裡學生聽到的字元數。回覆取消時先算沒聽到，瀏覽器回報過播放位置才會收到
/// `heard`，它會蓋掉前者；回覆在沒有任何聲音時被取消就不會有 `heard`。
pub fn heard_chars(event: &serde_json::Value) -> Option<usize> {
    match event["type"].as_str()? {
        "sglang.response.heard" => event["text_end"].as_u64().map(|n| n as usize),
        "response.done" if event["response"]["status"] == "cancelled" => Some(0),
        _ => None,
    }
}

/// 句內沒有時間資訊時用的語速，取自實測的 TTS（29 字約 7.9 秒）。
const CHARS_PER_SECOND: f64 = 3.5;
/// 少於這個字數聽不出內容，算沒聽到。
const MIN_HEARD_CHARS: usize = 4;
const LATIN_CHARS_PER_SECOND: f64 = 14.0;
const MIN_LATIN_HEARD_CHARS: usize = 12;

/// 算出學生聽到幾個字。cascade 的 `heard` 只到整句，蘇格拉底式回覆常常整則就是一句，
/// 所以用每句的進度與瀏覽器回報的播放位置，在句內按比例推算。
pub struct HeardTracker {
    /// 這則回覆到每句結尾的（字元數、音訊毫秒）
    progress: Vec<(usize, f64)>,
    played_ms: Option<f64>,
    chars_per_second: f64,
    min_heard_chars: usize,
}

impl Default for HeardTracker {
    fn default() -> Self {
        Self::for_language("zh-TW")
    }
}

impl HeardTracker {
    pub fn for_language(lang: &str) -> Self {
        let (chars_per_second, min_heard_chars) = match lang {
            "en" | "es" => (LATIN_CHARS_PER_SECOND, MIN_LATIN_HEARD_CHARS),
            _ => (CHARS_PER_SECOND, MIN_HEARD_CHARS),
        };
        Self {
            progress: Vec::new(),
            played_ms: None,
            chars_per_second,
            min_heard_chars,
        }
    }

    pub fn reset_turn(&mut self) {
        self.progress.clear();
        self.played_ms = None;
    }

    pub fn record_progress(&mut self, text_end: usize, audio_ms: f64) {
        self.progress.push((text_end, audio_ms));
    }

    pub fn estimated_heard(&self) -> usize {
        self.estimate()
    }

    pub fn from_client(&mut self, event: &serde_json::Value) {
        if event_kind(event) == Some("conversation.item.truncate") {
            self.played_ms = event["audio_end_ms"].as_f64();
        }
    }

    pub fn from_cascade(&mut self, event: &serde_json::Value) -> Option<usize> {
        match event_kind(event)? {
            "response.created" => {
                self.reset_turn();
                None
            }
            "sglang.response.progress" => {
                let text_end = event["text_end"].as_u64()? as usize;
                self.record_progress(text_end, event["audio_ms"].as_f64()?);
                None
            }
            _ => heard_chars(event).map(|chars| match event_kind(event) {
                Some("sglang.response.heard") => chars.max(self.estimate()),
                _ => chars,
            }),
        }
    }

    fn estimate(&self) -> usize {
        let Some(played) = self.played_ms else {
            return 0;
        };
        let mut before = (0, 0.0);
        let mut chars = None;
        for &(text_end, audio_ms) in &self.progress {
            if played <= audio_ms {
                let part = (played - before.1) / (audio_ms - before.1).max(1.0);
                chars = Some(before.0 + (part * (text_end - before.0) as f64) as usize);
                break;
            }
            before = (text_end, audio_ms);
        }
        let chars = chars.unwrap_or_else(|| {
            before.0 + ((played - before.1) / 1000.0 * self.chars_per_second) as usize
        });
        if chars < self.min_heard_chars {
            0
        } else {
            chars
        }
    }
}

/// 記下學生聽到多少；回覆還在產生時等它存好再寫。
pub async fn record_heard(state: &AppState, conversation: Uuid, chars: usize) {
    if !state.live.cut(conversation, chars) {
        save_heard(state, conversation, chars).await;
    }
}

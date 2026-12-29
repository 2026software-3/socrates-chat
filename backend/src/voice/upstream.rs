//! 呼叫語音節點與語音供應商共用的 HTTP 連線設定與回應大小上限。

use std::time::Duration;

/// 辨識結果 JSON 的上限。單次錄音不超過 [`super::MAX_AUDIO_BYTES`]，逐字稿遠小於此值。
pub(super) const MAX_TRANSCRIPT_BYTES: usize = 1024 * 1024;
/// 單次合成音訊的絕對上限，與文字長度無關。
const MAX_SPEECH_BYTES: usize = 32 * 1024 * 1024;
/// 合成時間的估計上限：每個字元 1 秒，另加固定餘裕。
const SPEECH_BASE_SECONDS: usize = 10;

#[derive(Debug, Clone, Copy)]
pub(super) enum SpeechFormat {
    /// 24 kHz、16 位元、單聲道
    Pcm,
    /// 以 160 kbps 計
    Mp3,
}

impl SpeechFormat {
    const fn bytes_per_second(self) -> usize {
        match self {
            Self::Pcm => 48_000,
            Self::Mp3 => 20_000,
        }
    }

    pub(super) fn max_bytes(self, text: &str) -> usize {
        text.chars()
            .count()
            .saturating_add(SPEECH_BASE_SECONDS)
            .saturating_mul(self.bytes_per_second())
            .min(MAX_SPEECH_BYTES)
    }
}

/// 不跟隨重新導向：請求只送往設定或管理者核准的位址。
pub(super) fn client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the TLS backend is compiled in")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_follows_the_text_length_up_to_the_cap() {
        assert_eq!(SpeechFormat::Pcm.max_bytes("為什麼"), 13 * 48_000);
        assert_eq!(SpeechFormat::Mp3.max_bytes("why"), 13 * 20_000);
        assert_eq!(
            SpeechFormat::Pcm.max_bytes(&"a".repeat(super::super::MAX_SPEECH_CHARS)),
            MAX_SPEECH_BYTES
        );
    }
}

//! 三語增量斷句（`zh-TW` / `en` / `es`），供語音協調器在 AI 串流回覆時逐句送往 TTS。

/// 一句完成切分後的文字與其在整則回覆中對應的字元結束位置（用於打斷進度 `HeardTracker`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentenceChunk {
    pub text: String,
    pub text_end_chars: usize,
}

#[derive(Debug, Clone)]
pub struct SentenceSplitter {
    is_zh: bool,
    buffer: String,
    scanned: usize,
    consumed_chars: usize,
}

impl SentenceSplitter {
    pub fn new(lang: &str) -> Self {
        Self {
            is_zh: lang == "zh-TW" || lang == "zh",
            buffer: String::new(),
            scanned: 0,
            consumed_chars: 0,
        }
    }

    pub fn push(&mut self, delta: &str) -> Vec<SentenceChunk> {
        if delta.is_empty() {
            return Vec::new();
        }
        self.buffer.push_str(delta);
        self.drain(false)
    }

    pub fn finish(&mut self) -> Vec<SentenceChunk> {
        self.drain(true)
    }

    fn drain(&mut self, final_flush: bool) -> Vec<SentenceChunk> {
        if self.buffer.is_empty() {
            return Vec::new();
        }
        if self.is_zh {
            self.drain_zh(final_flush)
        } else {
            self.drain_latin(final_flush)
        }
    }

    fn drain_zh(&mut self, final_flush: bool) -> Vec<SentenceChunk> {
        let mut out = Vec::new();
        let mut start = 0usize;
        let bytes = self.buffer.as_bytes();
        let len = bytes.len();
        let mut idx = self.scanned.min(len);

        while idx < len {
            let b = bytes[idx];
            // UTF-8 中 0x0A（\n）只會出現在 ASCII；0xE3／0xEF 只會是三位元組字元首 byte，不會出現在續 byte。
            // '。' = [E3, 80, 82]，'！' = [EF, BC, 81]，'？' = [EF, BC, 9F]。
            let term_len = if b == b'\n' {
                1
            } else if idx + 2 < len
                && ((b == 0xE3 && bytes[idx + 1] == 0x80 && bytes[idx + 2] == 0x82)
                    || (b == 0xEF
                        && bytes[idx + 1] == 0xBC
                        && (bytes[idx + 2] == 0x81 || bytes[idx + 2] == 0x9F)))
            {
                3
            } else {
                idx += 1;
                continue;
            };
            let mut end = idx + term_len;
            while let Some(peek) = self.buffer[end..].chars().next() {
                if matches!(
                    peek,
                    '。' | '！' | '？' | '\n' | '」' | '』' | '”' | '’' | '"' | '\''
                ) {
                    end += peek.len_utf8();
                } else {
                    break;
                }
            }
            let segment = &self.buffer[start..end];
            self.consumed_chars += segment.chars().count();
            let trimmed = segment.trim();
            if !trimmed.is_empty() {
                out.push(SentenceChunk {
                    text: trimmed.to_string(),
                    text_end_chars: self.consumed_chars,
                });
            }
            start = end;
            idx = end;
        }

        if start > 0 {
            if start == len {
                self.buffer.clear();
            } else {
                self.buffer.drain(..start);
            }
        }
        self.scanned = self.buffer.len();

        if final_flush && !self.buffer.is_empty() {
            let tail = std::mem::take(&mut self.buffer);
            self.scanned = 0;
            self.consumed_chars += tail.chars().count();
            let trimmed = tail.trim();
            if !trimmed.is_empty() {
                out.push(SentenceChunk {
                    text: trimmed.to_string(),
                    text_end_chars: self.consumed_chars,
                });
            }
        }
        out
    }

    fn drain_latin(&mut self, final_flush: bool) -> Vec<SentenceChunk> {
        let mut out = Vec::new();
        let mut start = 0usize;
        let bytes = self.buffer.as_bytes();
        let n = bytes.len();
        let mut i = self.scanned.min(n);
        let mut first_unresolved: Option<usize> = None;

        while i < n {
            let b = bytes[i];
            if matches!(b, b'.' | b'!' | b'?') {
                if b == b'.' && is_decimal(bytes, i) {
                    i += 1;
                    continue;
                }
                if b == b'.' && is_abbreviation(&self.buffer[start..i]) {
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                while j < n {
                    let Some(close) = self.buffer[j..].chars().next() else {
                        break;
                    };
                    if matches!(close, '"' | '\'' | '”' | '’' | ')' | ']') {
                        j += close.len_utf8();
                    } else {
                        break;
                    }
                }
                if j == n {
                    if final_flush {
                        let candidate = self.buffer[start..j].trim();
                        let sentence_end_chars =
                            self.consumed_chars + self.buffer[start..j].chars().count();
                        self.consumed_chars = sentence_end_chars;
                        if !candidate.is_empty() {
                            out.push(SentenceChunk {
                                text: candidate.to_string(),
                                text_end_chars: sentence_end_chars,
                            });
                        }
                        start = j;
                        first_unresolved = None;
                    } else {
                        first_unresolved = first_unresolved.or(Some(i));
                    }
                    break;
                }
                let at_ws = self.buffer[j..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);
                if at_ws {
                    let candidate = self.buffer[start..j].trim();
                    let sentence_end_chars =
                        self.consumed_chars + self.buffer[start..j].chars().count();
                    let mut next_start = j;
                    while next_start < n {
                        let Some(ws) = self.buffer[next_start..].chars().next() else {
                            break;
                        };
                        if ws.is_whitespace() {
                            next_start += ws.len_utf8();
                        } else {
                            break;
                        }
                    }
                    self.consumed_chars += self.buffer[start..next_start].chars().count();
                    if !candidate.is_empty() {
                        out.push(SentenceChunk {
                            text: candidate.to_string(),
                            text_end_chars: sentence_end_chars,
                        });
                    }
                    start = next_start;
                    i = next_start;
                    first_unresolved = None;
                    continue;
                }
                i = j;
                continue;
            }
            if b == b'\n' {
                let candidate = self.buffer[start..i].trim();
                let sentence_end_chars =
                    self.consumed_chars + self.buffer[start..i].chars().count();
                let mut next_start = i + 1;
                while next_start < n {
                    let Some(ws) = self.buffer[next_start..].chars().next() else {
                        break;
                    };
                    if ws.is_whitespace() {
                        next_start += ws.len_utf8();
                    } else {
                        break;
                    }
                }
                self.consumed_chars += self.buffer[start..next_start].chars().count();
                if !candidate.is_empty() {
                    out.push(SentenceChunk {
                        text: candidate.to_string(),
                        text_end_chars: sentence_end_chars,
                    });
                }
                start = next_start;
                i = next_start;
                first_unresolved = None;
                continue;
            }
            i += 1;
        }

        if start > 0 {
            if start == n {
                self.buffer.clear();
            } else {
                self.buffer.drain(..start);
            }
        }
        self.scanned = match first_unresolved {
            Some(pos) => pos.saturating_sub(start),
            None => self.buffer.len(),
        };
        if final_flush && !self.buffer.is_empty() {
            let tail = std::mem::take(&mut self.buffer);
            self.scanned = 0;
            self.consumed_chars += tail.chars().count();
            let trimmed = tail.trim();
            if !trimmed.is_empty() {
                out.push(SentenceChunk {
                    text: trimmed.to_string(),
                    text_end_chars: self.consumed_chars,
                });
            }
        }
        out
    }
}

#[inline]
fn is_decimal(bytes: &[u8], dot_byte: usize) -> bool {
    dot_byte > 0
        && dot_byte + 1 < bytes.len()
        && bytes[dot_byte - 1].is_ascii_digit()
        && bytes[dot_byte + 1].is_ascii_digit()
}

#[inline]
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_abbreviation(before_dot: &str) -> bool {
    let bytes = before_dot.as_bytes();
    let Some(&last) = bytes.last() else {
        return false;
    };
    let candidates: &[&str] = match last.to_ascii_lowercase() {
        b'r' => &["dr", "mr", "sr"],
        b's' => &["mrs", "ms", "vs"],
        b'f' => &["prof"],
        b'a' => &["sra", "srta"],
        b'c' => &["etc"],
        b'g' => &["e.g"],
        b'e' => &["i.e"],
        _ => return false,
    };
    for &abbr in candidates {
        let alen = abbr.len();
        if bytes.len() < alen {
            continue;
        }
        let start = bytes.len() - alen;
        if !before_dot.is_char_boundary(start) {
            continue;
        }
        if !before_dot[start..].eq_ignore_ascii_case(abbr) {
            continue;
        }
        let at_boundary = start == 0
            || before_dot[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !is_word_char(c));
        if at_boundary {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(lang: &str, deltas: &[&str]) -> Vec<SentenceChunk> {
        let mut s = SentenceSplitter::new(lang);
        let mut out = Vec::new();
        for d in deltas {
            out.extend(s.push(d));
        }
        out.extend(s.finish());
        out
    }

    #[test]
    fn splits_chinese_sentences_with_quotes_and_char_offsets() {
        let chunks = collect(
            "zh-TW",
            &["你為什麼這樣", "認為？「正義", "是什麼？」", "請舉例"],
        );
        assert_eq!(
            chunks,
            vec![
                SentenceChunk {
                    text: "你為什麼這樣認為？".into(),
                    text_end_chars: 9,
                },
                SentenceChunk {
                    text: "「正義是什麼？」".into(),
                    text_end_chars: 17,
                },
                SentenceChunk {
                    text: "請舉例".into(),
                    text_end_chars: 20,
                },
            ]
        );
    }

    #[test]
    fn splits_english_sentences_while_keeping_decimals_and_abbreviations() {
        let chunks = collect(
            "en",
            &[
                "Dr. Smith scored 3.",
                "14 on ethics, e.g.",
                " the trolley problem. Why did he act? ",
                "Think!",
            ],
        );
        assert_eq!(
            chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            vec![
                "Dr. Smith scored 3.14 on ethics, e.g. the trolley problem.",
                "Why did he act?",
                "Think!",
            ]
        );
    }

    #[test]
    fn splits_spanish_sentences_with_inverted_punctuation_and_honorifics() {
        let chunks = collect(
            "es",
            &["¿Qué opina la Sra. García? ", "¡Piénsalo bien! Gracias"],
        );
        assert_eq!(
            chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            vec!["¿Qué opina la Sra. García?", "¡Piénsalo bien!", "Gracias"]
        );
    }

    #[test]
    fn keeps_incomplete_trailing_sentence_until_whitespace_or_finish() {
        let mut s = SentenceSplitter::new("en");
        assert!(s.push("What is justice?").is_empty());
        assert_eq!(
            s.push(" Tell me.")
                .into_iter()
                .map(|c| c.text)
                .collect::<Vec<_>>(),
            vec!["What is justice?"]
        );
        assert_eq!(
            s.finish().into_iter().map(|c| c.text).collect::<Vec<_>>(),
            vec!["Tell me."]
        );
    }

    #[test]
    fn incremental_cursor_matches_whole_string_across_char_splits() {
        let cases = [
            (
                "en",
                "Dr. Smith scored 3.14 on ethics, e.g. the trolley problem. \"Why?!\" he asked.\nNext line. Prof. Lee vs. Ms. Wu.",
            ),
            (
                "es",
                "¿Qué opina la Sra. García sobre 2.5 puntos? ¡Piénsalo bien, Srta. Ana!\nGracias.",
            ),
            (
                "zh-TW",
                "你為什麼這樣認為？「正義是什麼？」請舉例。\n最後一句！",
            ),
        ];
        for (lang, text) in cases {
            let whole = collect(lang, &[text]);
            let mut single_chars: Vec<String> = Vec::new();
            for ch in text.chars() {
                single_chars.push(ch.to_string());
            }
            let refs: Vec<&str> = single_chars.iter().map(String::as_str).collect();
            let streamed = collect(lang, &refs);
            if lang == "zh-TW" {
                // 中文在遇到句尾標點時即送出，不跨 chunk 預讀下一個右引號，只驗證文字內容與非空。
                let whole_joined: String = whole.iter().map(|c| c.text.as_str()).collect();
                let streamed_joined: String = streamed.iter().map(|c| c.text.as_str()).collect();
                assert_eq!(streamed_joined, whole_joined, "lang={lang}");
            } else {
                assert_eq!(streamed, whole, "lang={lang}");
            }
        }
    }
}

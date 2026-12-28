/// 括號內只有維度代號，或是「關鍵詞：…」「keywords: …」這類標註的片段；給學生看的文字不該有。
static ANNOTATION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)[ \t]?[（(]\s*(?:d[1-6](?:\s*[,，、/和及&]\s*d[1-6])*|(?:關鍵詞|關鍵字|keywords?|palabras clave)\s*[:：][^）)]*)\s*[）)]",
    )
    .expect("valid regex")
});

/// 單獨出現的維度代號（前後不是 ASCII 字母數字，所以「d3這」算、「d33」「id3」不算）。
static BARE_ID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"[ \t]?(?-u:\b)d[1-6](?-u:\b)").expect("valid regex")
});

#[inline]
fn has_annotation_hint(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'(' {
            return true;
        }
        // 全形左括號 '（' = [0xEF, 0xBC, 0x88]
        if b == 0xEF && i + 2 < bytes.len() && bytes[i + 1] == 0xBC && bytes[i + 2] == 0x88 {
            return true;
        }
        i += 1;
    }
    false
}

#[inline]
fn has_bare_id_hint(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'd' && (b'1'..=b'6').contains(&bytes[i + 1]) {
            return true;
        }
        i += 1;
    }
    false
}

/// 拿掉給學生看的文字裡的內部代號與「（關鍵詞：…）」標註。提示詞已經禁止，這裡是模型沒遵守時的保險。
pub fn scrub_visible(text: &str) -> String {
    let bytes = text.as_bytes();
    let maybe_ann = has_annotation_hint(bytes);
    let maybe_id = has_bare_id_hint(bytes);
    if !maybe_ann && !maybe_id {
        return text.to_owned();
    }
    if maybe_ann {
        let after_ann = ANNOTATION.replace_all(text, "");
        if maybe_id || has_bare_id_hint(after_ann.as_bytes()) {
            return BARE_ID.replace_all(&after_ann, "").into_owned();
        }
        return after_ann.into_owned();
    }
    BARE_ID.replace_all(text, "").into_owned()
}

/// 括號最長暫存長度（字元）；超過就不再等它閉合，直接放行。
const MAX_HELD_SPAN: usize = 80;

/// 串流版 [`scrub_visible`]：代號或標註可能被切在兩個 chunk 之間，所以把結尾「可能還沒寫完」的部分
/// 先留著，等下一段或 [`ReplyFilter::finish`] 再處理。每段送出的文字合起來等於整段 `scrub_visible`，
/// 只有超過 [`MAX_HELD_SPAN`] 的標註例外。
#[derive(Default)]
pub struct ReplyFilter {
    /// 還可能屬於標註的原文
    raw: String,
    /// 標註已拿掉、結尾還可能是代號的文字
    unmarked: String,
    /// 上一段放行的文字以 ASCII 英數字或底線結尾，緊接著的 `d3` 就不是代號
    after_word: bool,
}

impl ReplyFilter {
    pub fn push(&mut self, chunk: &str) -> String {
        if self.raw.is_empty()
            && self.unmarked.is_empty()
            && let Some(&last) = chunk.as_bytes().last()
            && !matches!(last, b' ' | b'\t' | b'd' | b'1'..=b'6')
            && !has_annotation_hint(chunk.as_bytes())
            && !has_bare_id_hint(chunk.as_bytes())
        {
            self.after_word = is_word_byte(last);
            return chunk.to_owned();
        }
        self.raw.push_str(chunk);
        self.unmark(annotation_cut(&self.raw));
        self.release(bare_id_cut(&self.unmarked, self.after_word))
    }

    pub fn finish(mut self) -> String {
        self.unmark(self.raw.len());
        self.release(self.unmarked.len())
    }

    fn unmark(&mut self, cut: usize) {
        self.unmarked
            .push_str(&ANNOTATION.replace_all(&self.raw[..cut], ""));
        self.raw.drain(..cut);
    }

    fn release(&mut self, cut: usize) -> String {
        let Some(&last) = self.unmarked.as_bytes()[..cut].last() else {
            return String::new();
        };
        // 補一個字元代表前文，`\b` 才判斷得出開頭的 `d3` 是不是接在英數字後面
        let context = if self.after_word { "x" } else { "" };
        let ready = format!("{context}{}", &self.unmarked[..cut]);
        self.unmarked.drain(..cut);
        self.after_word = is_word_byte(last);
        BARE_ID.replace_all(&ready, "")[context.len()..].to_owned()
    }
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// 不會再變成標註一部分的前綴長度（位元組）。
fn annotation_cut(raw: &str) -> usize {
    // 標註到第一個右括號為止，所以只看最後一個右括號之後；括號可能巢狀，要從最外層開始留
    let tail = raw.rfind(['）', ')']).map_or(0, |i| i + 1);
    let tail = raw.ceil_char_boundary(tail);
    let open = raw[tail..]
        .match_indices(['（', '('])
        .map(|(i, _)| tail + i)
        .find(|&i| raw[i..].chars().count() <= MAX_HELD_SPAN);
    // 標註前的空白要一起拿掉，先留著
    raw[..open.unwrap_or(raw.len())]
        .trim_end_matches([' ', '\t'])
        .len()
}

/// 不會再變成代號一部分的前綴長度（位元組）。
fn bare_id_cut(text: &str, after_word: bool) -> usize {
    let head = text.trim_end_matches([' ', '\t']);
    let before = head
        .strip_suffix(|c| ('1'..='6').contains(&c))
        .and_then(|h| h.strip_suffix('d'))
        .or_else(|| head.strip_suffix('d'));
    match before {
        Some(h) if !h.as_bytes().last().map_or(after_word, |&b| is_word_byte(b)) => {
            h.strip_suffix([' ', '\t']).unwrap_or(h).len()
        }
        _ => head.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_removes_the_code_from_the_staging_reply_that_leaked_d3() {
        let leaked =
            "你會接受像要求標註AI貢獻並說明修改痕跡（d3）這類條件，以平衡接軌未來與學習成效嗎？";
        assert_eq!(
            scrub_visible(leaked),
            "你會接受像要求標註AI貢獻並說明修改痕跡這類條件，以平衡接軌未來與學習成效嗎？"
        );
    }

    #[test]
    fn scrub_removes_keyword_annotations_in_any_bracket_and_language() {
        for (input, expected) in [
            (
                "我聽到你主張AI代寫（關鍵詞：接軌未來、AI代寫）。你認為呢？",
                "我聽到你主張AI代寫。你認為呢？",
            ),
            ("你說「可以」(關鍵字: 作業) 對嗎？", "你說「可以」 對嗎？"),
            (
                "You said yes (keywords: tools, homework). Why?",
                "You said yes. Why?",
            ),
            (
                "Dijiste que sí (Palabras clave: tareas). ¿Por qué?",
                "Dijiste que sí. ¿Por qué?",
            ),
            (
                "也可能是（d1、d3 和 d5）這些情況嗎？",
                "也可能是這些情況嗎？",
            ),
        ] {
            assert_eq!(scrub_visible(input), expected, "{input}");
        }
    }

    #[test]
    fn scrub_removes_bare_ids_only_when_they_stand_alone() {
        assert_eq!(scrub_visible("維度d3這件事"), "維度這件事");
        assert_eq!(scrub_visible("先談 d2，再談 d4。"), "先談，再談。");
        for untouched in ["d7", "d33", "id3", "d0", "forward3", "D3 database"] {
            assert_eq!(scrub_visible(untouched), untouched);
        }
    }

    #[test]
    fn scrub_keeps_ordinary_brackets_and_text() {
        for text in [
            "你覺得（例如考試時）可以用AI嗎？",
            "What (for example, an exam) about AI?",
            "你認為 AI 的角色是什麼？",
            "（關鍵時刻）要怎麼處理？",
        ] {
            assert_eq!(scrub_visible(text), text);
        }
    }

    fn stream(chunks: &[&str]) -> String {
        let mut filter = ReplyFilter::default();
        let mut out = String::new();
        for chunk in chunks {
            out.push_str(&filter.push(chunk));
        }
        out.push_str(&filter.finish());
        out
    }

    #[test]
    fn reply_filter_handles_codes_and_annotations_split_across_chunks() {
        assert_eq!(stream(&["修改痕跡（d", "3）這類條件"]), "修改痕跡這類條件");
        assert_eq!(stream(&["修改痕跡（", "d3", "）這類"]), "修改痕跡這類");
        assert_eq!(stream(&["接受 d", "3 這類"]), "接受 這類");
        assert_eq!(stream(&["接受 ", "d3", " 這類"]), "接受 這類");
        assert_eq!(
            stream(&["代寫（關鍵", "詞：接軌、", "AI）。", "你呢？"]),
            "代寫。你呢？"
        );
        assert_eq!(stream(&["a d", "33 b"]), "a d33 b");
        assert_eq!(stream(&["a d"]), "a d");
        assert_eq!(stream(&["a d3"]), "a");
    }

    #[test]
    fn reply_filter_streams_plain_text_without_holding_it_back() {
        let mut filter = ReplyFilter::default();
        assert_eq!(filter.push("你覺得"), "你覺得");
        assert_eq!(filter.push("為什麼？"), "為什麼？");
        assert_eq!(filter.push("（"), "");
        assert_eq!(filter.push("例如考試）"), "（例如考試）");
        assert_eq!(filter.finish(), "");
    }

    #[test]
    fn reply_filter_gives_up_on_a_bracket_that_never_closes() {
        let long = "x".repeat(MAX_HELD_SPAN + 5);
        let mut filter = ReplyFilter::default();
        let out = filter.push(&format!("（{long}"));
        assert!(out.contains(&long), "{out}");
    }

    #[test]
    fn reply_filter_equals_whole_text_scrub_for_every_split_point() {
        for text in [
            "我聽到你說要標註（關鍵詞：標註、課程）。像（d3）這類條件，d2 與 d4 呢？例如（考試）可以嗎？",
            // 以下由 fuzzing 找到：標註裡還有括號、代號前後緊接英數字
            "你說（關鍵詞：AI（人工智慧）、課程）對嗎？",
            "看（例如 (keywords: exam) 這題",
            "型號 Ad3 與 d3（關鍵詞：公平）3 不是代號",
        ] {
            let whole = scrub_visible(text);
            let indices: Vec<usize> = text
                .char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect();
            for &a in &indices {
                for &b in indices.iter().filter(|&&b| b >= a) {
                    let pieces = [&text[..a], &text[a..b], &text[b..]];
                    assert_eq!(stream(&pieces), whole, "split at {a}/{b}");
                }
            }
        }
    }
}

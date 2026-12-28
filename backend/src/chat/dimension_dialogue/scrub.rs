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
pub(super) const MAX_HELD_SPAN: usize = 80;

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

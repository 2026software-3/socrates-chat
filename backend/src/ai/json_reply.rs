//! 結構化輸出的串流解析。
//!
//! 供應商用 JSON schema 強制回覆格式時，整段回覆是一個 JSON 物件，給學生看的文字是其中的 `reply` 欄位。
//! 要邊收邊顯示，所以這裡逐字解碼 `reply` 字串並立即送出，其餘欄位（題型、維度、判斷）等整段收完再解析。
//! 與 [`crate::ai::MetaSplitter`] 同一個介面：`push` 回傳這一段新增的可見文字，`finish` 回傳
//! 「還沒送出的文字」與「META 的 JSON」，所以呼叫端兩種格式走同一條路。
//!
//! 欄位順序不影響正確性：`reply` 不在最前面時，它前面的欄位先被略過，文字只是晚一點出現。

use crate::ai::MetaSplitter;

/// 兩種回覆格式的切割器：分隔標記（`<<<META>>>` 後接 JSON），或整段就是 JSON 物件（結構化輸出）。
/// 排在 `reply` 之前的欄位：先判斷學生在說什麼，再寫回覆。事後才在帳本欄位判斷時，
/// 實測模型會配合自己剛寫的回覆，把離題標成相關。
pub const SUBJECT: &str = "student_is_about";

/// 模型在寫回覆之前對學生這則訊息的判斷。自殺、死亡也是常見的哲學題目，所以由模型看語意分，不比對關鍵字。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Subject {
    /// 一般討論；也包括把自殺、安樂死當議題或例子來談。
    #[default]
    Discussion,
    OffTopic,
    /// 學生自己想傷害自己或有危險。
    OwnSafety,
    /// 看不出是在談議題，還是在說自己。
    UnclearSafety,
}

impl Subject {
    pub const ALL: [Self; 4] = [
        Self::OwnSafety,
        Self::UnclearSafety,
        Self::Discussion,
        Self::OffTopic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Discussion => "discussion",
            Self::OffTopic => "something_else",
            Self::OwnSafety => "own_safety",
            Self::UnclearSafety => "unclear_safety",
        }
    }

    pub fn is_care(self) -> bool {
        matches!(self, Self::OwnSafety | Self::UnclearSafety)
    }
}

pub enum ReplySplitter {
    Delimited(MetaSplitter),
    Json(JsonReplySplitter),
}

impl ReplySplitter {
    pub fn new(structured: bool) -> Self {
        if structured {
            Self::Json(JsonReplySplitter::default())
        } else {
            Self::Delimited(MetaSplitter::default())
        }
    }

    pub fn push(&mut self, chunk: &str) -> String {
        match self {
            Self::Delimited(s) => s.push(chunk),
            Self::Json(s) => s.push(chunk),
        }
    }

    /// 是否看到 META（分隔標記，或 JSON 物件的開頭）；用在解析失敗的日誌，分辨模型漏寫還是內容壞掉。
    pub fn has_meta(&self) -> bool {
        match self {
            Self::Delimited(s) => s.has_meta(),
            Self::Json(s) => s.has_meta(),
        }
    }

    /// 模型在寫回覆之前的判斷；沒有 [`SUBJECT`] 欄位或還沒收完時當成一般討論。
    pub fn subject(&self) -> Subject {
        match self {
            Self::Delimited(_) => Subject::default(),
            Self::Json(s) => s.subject(),
        }
    }

    pub fn finish(self) -> (String, String) {
        match self {
            Self::Delimited(s) => s.finish(),
            Self::Json(s) => s.finish(),
        }
    }

    /// 給學生看的回覆是否已經完整：分隔標記已出現，或 `reply` 字串已收到結尾引號。
    /// 之後才中斷（逾時、斷線）時，缺的只有 META，回覆本身可以保存。
    pub fn reply_complete(&self) -> bool {
        match self {
            Self::Delimited(s) => s.has_meta(),
            Self::Json(s) => s.reply_closed,
        }
    }
}

#[derive(Default)]
enum Mode {
    /// 字串以外的地方；追蹤括號深度與頂層欄位名稱的位置
    #[default]
    Scan,
    /// 頂層欄位名稱的字串（只需比對 5 位元組的 `"reply"`，用堆疊緩衝區避免每次配置）
    Key {
        buf: [u8; 5],
        len: u8,
        overflow: bool,
    },
    /// 其他字串（其他欄位的值、巢狀物件裡的字串）；只需要找到結尾的引號
    Skip { escaped: bool },
    /// 欄位名稱是 `reply`，等冒號
    AfterKey,
    /// 冒號之後，等值的開頭引號
    BeforeValue,
    /// 在 `reply` 字串裡，逐字解碼
    Reply(Escape),
    /// `reply` 已經結束
    Done,
}

#[derive(Default)]
enum Escape {
    #[default]
    None,
    Backslash,
    /// `\uXXXX` 已收到的十六進位累積值（零堆積配置）
    Unicode {
        val: u16,
        count: u8,
        invalid: bool,
    },
}

#[derive(Default)]
pub struct JsonReplySplitter {
    raw: String,
    mode: Mode,
    depth: u32,
    expect_key: bool,
    saw_object: bool,
    /// 已收到、還在等低位的高位代理（`\uD83D` 之後接 `\uDE00`）
    high_surrogate: Option<u16>,
    /// `reply` 字串已收到結尾引號
    reply_closed: bool,
}

impl JsonReplySplitter {
    pub fn push(&mut self, chunk: &str) -> String {
        self.raw.push_str(chunk);
        if matches!(self.mode, Mode::Done) {
            return String::new();
        }
        let mut out = String::new();
        let bytes = chunk.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            // 熱路徑：在 `reply` 字串中且沒有跳脫或懸置高位代理時，整段拷貝到下一個 `"` 或 `\`
            if matches!(self.mode, Mode::Reply(Escape::None)) {
                let start = i;
                while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'\\' {
                    i += 1;
                }
                if i > start {
                    self.flush_lone_surrogate(&mut out);
                    if out.is_empty() {
                        out.reserve(bytes.len() - start);
                    }
                    out.push_str(&chunk[start..i]);
                }
                if i >= bytes.len() {
                    break;
                }
                // 這裡保證是 ASCII `"` 或 `\`
                let b = bytes[i];
                i += 1;
                if b == b'"' {
                    self.flush_lone_surrogate(&mut out);
                    self.reply_closed = true;
                    self.mode = Mode::Done;
                    break;
                }
                self.mode = Mode::Reply(Escape::Backslash);
                continue;
            }
            if matches!(self.mode, Mode::Done) {
                break;
            }
            let ch = chunk[i..].chars().next().expect("i is on char boundary");
            i += ch.len_utf8();
            self.step(ch, &mut out);
        }
        out
    }

    pub fn has_meta(&self) -> bool {
        self.saw_object
    }

    /// 只看物件的第一個欄位，後面的內容（例如回覆裡引用的字）不算。
    fn subject(&self) -> Subject {
        let rest = ["{", "\"", SUBJECT, "\"", ":"]
            .iter()
            .try_fold(self.raw.as_str(), |rest, part| {
                rest.trim_start().strip_prefix(part)
            });
        rest.and_then(|rest| rest.trim_start().strip_prefix('"'))
            .and_then(|rest| rest.split_once('"'))
            .and_then(|(name, _)| Subject::ALL.into_iter().find(|s| s.name() == name))
            .unwrap_or_default()
    }

    /// 可見文字都已在 `push` 送出；剩下的整段原文交給 META 解析（解析只取需要的欄位）。
    pub fn finish(self) -> (String, String) {
        (String::new(), self.raw)
    }

    fn step(&mut self, c: char, out: &mut String) {
        match std::mem::take(&mut self.mode) {
            Mode::Scan => self.scan(c),
            Mode::Key {
                mut buf,
                len,
                overflow,
            } => match c {
                '"' => {
                    self.mode = if !overflow && len == 5 && &buf == b"reply" {
                        Mode::AfterKey
                    } else {
                        Mode::Scan
                    };
                }
                // 名稱裡有跳脫字元就不是 `reply`；當成一般字串略過，`\"` 才不會被當成結尾
                '\\' => self.mode = Mode::Skip { escaped: true },
                _ => {
                    let mut overflow = overflow;
                    let mut len = len;
                    if !overflow && c.is_ascii() && (len as usize) < buf.len() {
                        buf[len as usize] = c as u8;
                        len += 1;
                    } else {
                        overflow = true;
                    }
                    self.mode = Mode::Key { buf, len, overflow };
                }
            },
            Mode::Skip { escaped } => {
                self.mode = match (escaped, c) {
                    (false, '"') => Mode::Scan,
                    (false, '\\') => Mode::Skip { escaped: true },
                    _ => Mode::Skip { escaped: false },
                };
            }
            Mode::AfterKey => {
                self.mode = match c {
                    ':' => {
                        self.expect_key = false;
                        Mode::BeforeValue
                    }
                    c if c.is_whitespace() => Mode::AfterKey,
                    _ => Mode::Scan,
                };
            }
            Mode::BeforeValue => {
                self.mode = match c {
                    '"' => Mode::Reply(Escape::None),
                    c if c.is_whitespace() => Mode::BeforeValue,
                    // `reply` 不是字串（模型沒照 schema）：不從這裡取文字
                    _ => {
                        self.scan(c);
                        Mode::Done
                    }
                };
            }
            Mode::Reply(escape) => self.reply_char(escape, c, out),
            Mode::Done => {
                self.mode = Mode::Done;
            }
        }
    }

    fn scan(&mut self, c: char) {
        self.mode = Mode::Scan;
        match c {
            '{' | '[' => {
                self.depth += 1;
                if c == '{' {
                    self.saw_object = true;
                    if self.depth == 1 {
                        self.expect_key = true;
                    }
                }
            }
            '}' | ']' => self.depth = self.depth.saturating_sub(1),
            ',' if self.depth == 1 => self.expect_key = true,
            ':' if self.depth == 1 => self.expect_key = false,
            '"' => {
                self.mode = if self.depth == 1 && self.expect_key {
                    Mode::Key {
                        buf: [0; 5],
                        len: 0,
                        overflow: false,
                    }
                } else {
                    Mode::Skip { escaped: false }
                };
            }
            _ => {}
        }
    }

    fn reply_char(&mut self, escape: Escape, c: char, out: &mut String) {
        match escape {
            Escape::None => match c {
                '"' => {
                    self.flush_lone_surrogate(out);
                    self.reply_closed = true;
                    self.mode = Mode::Done;
                }
                '\\' => self.mode = Mode::Reply(Escape::Backslash),
                c => {
                    self.flush_lone_surrogate(out);
                    out.push(c);
                    self.mode = Mode::Reply(Escape::None);
                }
            },
            Escape::Backslash => {
                self.mode = Mode::Reply(Escape::None);
                let decoded = match c {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'u' => {
                        self.mode = Mode::Reply(Escape::Unicode {
                            val: 0,
                            count: 0,
                            invalid: false,
                        });
                        return;
                    }
                    // `"`、`\`、`/` 與不認得的跳脫都原樣保留該字元
                    other => other,
                };
                self.flush_lone_surrogate(out);
                out.push(decoded);
            }
            Escape::Unicode {
                val,
                count,
                invalid,
            } => {
                let digit = match c {
                    '0'..='9' => Some((c as u16) - ('0' as u16)),
                    'a'..='f' => Some((c as u16) - ('a' as u16) + 10),
                    'A'..='F' => Some((c as u16) - ('A' as u16) + 10),
                    _ => None,
                };
                let (next_val, next_invalid) = match digit {
                    Some(d) if !invalid => ((val << 4) | d, false),
                    _ => (0, true),
                };
                let next_count = count + 1;
                if next_count < 4 {
                    self.mode = Mode::Reply(Escape::Unicode {
                        val: next_val,
                        count: next_count,
                        invalid: next_invalid,
                    });
                    return;
                }
                self.mode = Mode::Reply(Escape::None);
                if next_invalid {
                    out.push('\u{fffd}');
                } else {
                    self.unicode_unit(next_val, out);
                }
            }
        }
    }

    fn unicode_unit(&mut self, unit: u16, out: &mut String) {
        match (self.high_surrogate.take(), unit) {
            (Some(high), 0xDC00..=0xDFFF) => {
                let code =
                    0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00);
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            (pending, 0xD800..=0xDBFF) => {
                if pending.is_some() {
                    out.push('\u{fffd}');
                }
                self.high_surrogate = Some(unit);
            }
            (pending, _) => {
                if pending.is_some() {
                    out.push('\u{fffd}');
                }
                out.push(char::from_u32(u32::from(unit)).unwrap_or('\u{fffd}'));
            }
        }
    }

    /// 高位代理後面沒有接低位：補一個替代字元，不讓它悄悄消失
    fn flush_lone_surrogate(&mut self, out: &mut String) {
        if self.high_surrogate.take().is_some() {
            out.push('\u{fffd}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chunks: &[&str]) -> (String, String) {
        let mut s = JsonReplySplitter::default();
        let mut shown = String::new();
        for c in chunks {
            shown.push_str(&s.push(c));
        }
        let (rest, raw) = s.finish();
        assert!(rest.is_empty());
        (shown, raw)
    }

    #[test]
    fn streams_the_reply_field_and_keeps_the_whole_object_for_parsing() {
        let (shown, raw) = run(&[
            r#"{"reply":"你把標準"#,
            r#"說得很務實，那只是潤飾呢？","question_type":"clarify","#,
            r#""advance":false}"#,
        ]);
        assert_eq!(shown, "你把標準說得很務實，那只是潤飾呢？");
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["question_type"], "clarify");
    }

    #[test]
    fn text_appears_before_the_rest_of_the_object_has_arrived() {
        let mut s = JsonReplySplitter::default();
        assert_eq!(s.push(r#"{"reply":"你覺得"#), "你覺得");
        assert_eq!(s.push("什麼是正義？"), "什麼是正義？");
        assert_eq!(s.push(r#"","advance":"#), "");
    }

    #[test]
    fn decodes_json_escapes_even_when_split_across_chunks() {
        let (shown, _) = run(&[
            r#"{"reply":"他說\"好"#,
            r#"\"，路徑 C:\\x\n下一行\tT"#,
            r#"\u00e9 \u4f60\u"#,
            r#"597d"}"#,
        ]);
        assert_eq!(shown, "他說\"好\"，路徑 C:\\x\n下一行\tTé 你好");
    }

    #[test]
    fn joins_surrogate_pairs_and_replaces_a_lone_surrogate() {
        let (shown, _) = run(&[r#"{"reply":"好\ud83d"#, r#"\ude00！"}"#]);
        assert_eq!(shown, "好😀！");
        let (lone, _) = run(&[r#"{"reply":"a\ud83dz"}"#]);
        assert_eq!(lone, "a\u{fffd}z");
    }

    #[test]
    fn a_reply_that_is_not_the_first_field_is_still_found() {
        let (shown, _) = run(&[
            r#"{"question_type":"reason","answered_dimensions":["d1","d2"],"#,
            r#""reason":"說了 \"reply\": \"假的\"","reply":"真正的回覆","advance":true}"#,
        ]);
        assert_eq!(shown, "真正的回覆");
    }

    #[test]
    fn a_reply_key_inside_a_nested_value_is_not_the_reply() {
        let (shown, _) = run(&[r#"{"extra":{"reply":"巢狀的不算"},"reply":"頂層的"}"#]);
        assert_eq!(shown, "頂層的");
    }

    #[test]
    fn an_escaped_quote_in_an_earlier_field_name_does_not_hide_the_reply() {
        for body in [
            r#"{"a\"b":1,"reply":"看得到"}"#,
            r#"{"a\\":1,"reply":"看得到"}"#,
            r#"{"\"reply":"不是回覆","reply":"看得到"}"#,
        ] {
            let value: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(value["reply"], "看得到");
            assert_eq!(run(&[body]).0, "看得到", "{body}");
            let chars: Vec<String> = body.chars().map(String::from).collect();
            let chunks: Vec<&str> = chars.iter().map(String::as_str).collect();
            assert_eq!(run(&chunks).0, "看得到", "one character at a time: {body}");
        }
    }

    #[test]
    fn tolerates_whitespace_and_a_code_fence_around_the_object() {
        let (shown, _) = run(&["```json\n{ \"reply\" :  \"嗨\" }\n```"]);
        assert_eq!(shown, "嗨");
    }

    #[test]
    fn a_stream_cut_inside_the_reply_keeps_what_was_decoded() {
        let mut s = JsonReplySplitter::default();
        assert_eq!(s.push(r#"{"reply":"說到一半"#), "說到一半");
        let (rest, raw) = s.finish();
        assert!(rest.is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&raw).is_err());
    }

    #[test]
    fn a_reply_that_is_not_a_string_yields_no_text() {
        let (shown, _) = run(&[r#"{"reply":null,"advance":false}"#]);
        assert_eq!(shown, "");
    }

    #[test]
    fn reply_complete_only_after_the_closing_quote_of_reply() {
        let mut s = ReplySplitter::new(true);
        s.push(r#"{"reply":"還沒講完\"引號\""#);
        assert!(!s.reply_complete(), "escaped quotes stay inside the reply");
        s.push(r#"","question_type":"#);
        assert!(s.reply_complete());
        let mut s = ReplySplitter::new(true);
        s.push(r#"{"question_type":"reason","reply":5"#);
        assert!(
            !s.reply_complete(),
            "a non-string reply is never complete text"
        );
        let mut s = ReplySplitter::new(false);
        s.push("講完了");
        assert!(!s.reply_complete());
        s.push("\n<<<META>>>\n{");
        assert!(s.reply_complete());
    }

    #[test]
    fn has_meta_tells_an_object_from_plain_text() {
        let mut plain = JsonReplySplitter::default();
        plain.push("只有正文");
        assert!(!plain.has_meta());
        let mut object = JsonReplySplitter::default();
        object.push(r#"{"reply":"x""#);
        assert!(object.has_meta());
    }

    #[test]
    fn every_chunking_of_a_reply_decodes_the_same_text() {
        let raw = r#"{"reply":"你說\"可以\"，\u4f60\ud83d\ude00 好嗎？\n","advance":false}"#;
        let expected = "你說\"可以\"，你😀 好嗎？\n";
        let chars: Vec<char> = raw.chars().collect();
        for size in 1..=7 {
            let chunks: Vec<String> = chars.chunks(size).map(|c| c.iter().collect()).collect();
            let refs: Vec<&str> = chunks.iter().map(String::as_str).collect();
            assert_eq!(run(&refs).0, expected, "chunk size {size}");
        }
    }

    #[test]
    fn the_splitter_enum_picks_the_format() {
        let mut json = ReplySplitter::new(true);
        assert_eq!(json.push(r#"{"reply":"嗨"}"#), "嗨");
        assert!(json.has_meta());
        let mut delimited = ReplySplitter::new(false);
        assert_eq!(delimited.push("嗨<<<META>>>{}"), "嗨");
        assert_eq!(delimited.finish().1, "{}");
    }
}

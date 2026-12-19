//! AI 回覆的語言檢驗。
//!
//! 正文先放進緩衝區，寫完一個句子或累積滿一個視窗才計算非目標語言的占比，合格才送出；超過門檻時
//! 呼叫端中斷上游，帶著已送出的前半段請模型接著寫。接續次數用完就直接放行，不讓學生卡在錯誤畫面。
//!
//! 視窗與占比都以單位計算：漢字一字一個，英文、西班牙文這類拼音文字一個詞一個，標點、數字與空白
//! 不算，中文與拼音文字的視窗才包含差不多份量的內容。英文與西班牙文同為
//! 拉丁字母，由 `lingua` 判斷整個視窗的拉丁字母部分屬於哪一種。

use std::sync::LazyLock;

use lingua::{Language, LanguageDetector, LanguageDetectorBuilder};

/// 少於這個單位數不判斷：短句偵測不可靠（`No` 在英文與西班牙文都成立）。
pub const MIN_UNITS: usize = 4;

/// 在 OpenCC 簡轉繁字表（`STCharacters.txt`，Apache-2.0）中以自己為繁體候選之一的字，繁體文字裡也是
/// 正確用字（台、后、里、范、游……）。由該字表產生，見 THIRD-PARTY-NOTICES。
const SHARED_HANZI: &str = "㐹万丑丰了于云亘仆仇价仿伙余佛佣俊修借僵克党冬准凌几凶出划刮制千升卜占卷厂厘只台叶吁吃合吊同后向周咨咸咽哄唇喂噪回困夫夸奸姜娘它家尸局岩岳巨布帘席干幸广庵弦彩征御志念恤愈愿戚才扎托扣折抵拐挂挨挽据搜斗旋昆暗曲朱朴杆杠杯杰松板极柜栗核梁欲沈沾泛注涂涌淀游漓熏玩璇症皂矩确私秋种筑系胄背胜胡腊腌膻致舍芸苔苹范荐蒙蔑虫蚝蜡蝎表谷跖辟适郁酸采里雕面";

static DETECTOR: LazyLock<LanguageDetector> = LazyLock::new(|| {
    LanguageDetectorBuilder::from_languages(&[
        Language::Chinese,
        Language::English,
        Language::Spanish,
    ])
    .with_minimum_relative_distance(0.1)
    .build()
});

/// 各欄位的說明見 `.env.example` 的 `LANGUAGE_GUARD*`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuardSettings {
    pub window_units: usize,
    pub max_foreign_share: f64,
    pub max_retries: u32,
}

impl Default for GuardSettings {
    fn default() -> Self {
        Self {
            window_units: 40,
            max_foreign_share: 0.30,
            max_retries: 2,
        }
    }
}

impl GuardSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(10..=400).contains(&self.window_units) {
            return Err("LANGUAGE_GUARD_WINDOW_UNITS must be between 10 and 400".into());
        }
        if !(self.max_foreign_share > 0.0 && self.max_foreign_share < 1.0) {
            return Err(
                "LANGUAGE_GUARD_MAX_FOREIGN_SHARE must be greater than 0 and less than 1".into(),
            );
        }
        if self.max_retries > 5 {
            return Err("LANGUAGE_GUARD_MAX_RETRIES must be between 0 and 5".into());
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub judged: usize,
    pub foreign: usize,
}

impl Share {
    pub fn ratio(&self) -> f64 {
        if self.judged == 0 {
            0.0
        } else {
            self.foreign as f64 / self.judged as f64
        }
    }

    pub fn exceeds(&self, max_foreign_share: f64) -> bool {
        self.judged >= MIN_UNITS && self.ratio() > max_foreign_share
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FFFF}')
}

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}')
}

fn is_simplified(c: char) -> bool {
    if SHARED_HANZI.contains(c) {
        return false;
    }
    let mut buf = [0u8; 4];
    let s: &str = c.encode_utf8(&mut buf);
    hanconv::s2t(s) != s && hanconv::t2s(s) == s
}

pub fn foreign_share(target: &str, text: &str) -> Share {
    if !matches!(target, "zh-TW" | "en" | "es") {
        return Share::default();
    }
    let mut share = Share::default();
    let mut latin = String::new();
    let mut latin_words = 0;
    // 正在讀的詞：Some(true) 是拉丁字母詞，Some(false) 是其他文字（日文假名、韓文、西里爾字母……）
    let mut word: Option<bool> = None;
    for c in text.chars() {
        if is_cjk(c) {
            word = None;
            share.judged += 1;
            if target != "zh-TW" || is_simplified(c) {
                share.foreign += 1;
            }
            continue;
        }
        if c.is_alphabetic() || (word.is_some() && (c == '\'' || c == '’' || c == '-')) {
            if word.is_none() {
                let is_latin_word = is_latin(c);
                word = Some(is_latin_word);
                share.judged += 1;
                if is_latin_word {
                    latin_words += 1;
                    latin.push(' ');
                    if target == "zh-TW" {
                        share.foreign += 1;
                    }
                } else {
                    share.foreign += 1;
                }
            }
            if word == Some(true) {
                latin.push(c);
            }
            continue;
        }
        word = None;
    }
    if target != "zh-TW" && latin_words >= MIN_UNITS {
        let other = match DETECTOR.detect_language_of(&latin) {
            Some(Language::English) => target != "en",
            Some(Language::Spanish) => target != "es",
            _ => false,
        };
        if other {
            share.foreign += latin_words;
        }
    }
    share
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rejected {
    pub share: Share,
}

/// 同一個片段裡前面的視窗合格、後面的視窗被攔下時，`passed` 與 `rejected` 都有值：`passed` 照樣要送出。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Pushed {
    pub passed: String,
    pub rejected: Option<Rejected>,
}

/// 收到 [`Rejected`] 時，呼叫端用已送出的文字發起接續請求並呼叫 [`Monitor::begin_continuation`]，
/// 之後新串流的片段照樣交給 [`Monitor::push`]。
#[derive(Debug)]
pub struct Monitor {
    target: String,
    settings: GuardSettings,
    retries_left: u32,
    pending: String,
    passing: bool,
    lead: Option<Lead>,
}

#[derive(Debug)]
struct Lead {
    sent: String,
    buffer: String,
}

impl Monitor {
    pub fn new(target: &str, settings: GuardSettings) -> Self {
        Self {
            target: target.to_string(),
            settings,
            retries_left: settings.max_retries,
            pending: String::new(),
            passing: false,
            lead: None,
        }
    }

    pub fn gave_up(&self) -> bool {
        self.passing
    }

    pub fn push(&mut self, text: &str) -> Pushed {
        let mut out = Pushed::default();
        let Some(text) = self.take_lead(text) else {
            return out;
        };
        self.pending.push_str(&text);
        if self.passing {
            out.passed = std::mem::take(&mut self.pending);
            return out;
        }
        while let Some(cut) = self.next_window() {
            let window: String = self.pending.drain(..cut).collect();
            match self.judge(window, false) {
                Ok(window) => out.passed.push_str(&window),
                Err(rejected) => {
                    out.rejected = Some(rejected);
                    return out;
                }
            }
            if self.passing {
                out.passed.push_str(&std::mem::take(&mut self.pending));
                break;
            }
        }
        out
    }

    pub fn finish(&mut self) -> Pushed {
        if let Some(lead) = self.lead.take() {
            let rest = strip_repeat(&lead.sent, &lead.buffer);
            self.pending.push_str(&rest);
        }
        let window = std::mem::take(&mut self.pending);
        if window.is_empty() || self.passing {
            return Pushed {
                passed: window,
                rejected: None,
            };
        }
        match self.judge(window, true) {
            Ok(passed) => Pushed {
                passed,
                rejected: None,
            },
            Err(rejected) => Pushed {
                passed: String::new(),
                rejected: Some(rejected),
            },
        }
    }

    /// 模型接續時常把已送出的文字再寫一次，記下來以便去掉。
    pub fn begin_continuation(&mut self, sent: &str) {
        self.pending.clear();
        self.lead = Some(Lead {
            sent: sent.to_string(),
            buffer: String::new(),
        });
    }

    /// 回覆最後一段可能不足 [`MIN_UNITS`]（例如結尾的「谢谢。」）：漢字逐字判斷、不靠統計偵測，
    /// 所以最後一段只要有漢字就照樣判斷；拼音文字的短句仍不判斷。
    fn judge(&mut self, window: String, last: bool) -> Result<String, Rejected> {
        let max = self.settings.max_foreign_share;
        let mut share = foreign_share(&self.target, &window);
        if last && share.judged < MIN_UNITS {
            let hanzi: String = window.chars().filter(|&c| is_cjk(c)).collect();
            share = foreign_share(&self.target, &hanzi);
            if share.judged == 0 || share.ratio() <= max {
                return Ok(window);
            }
        } else if !share.exceeds(max) {
            return Ok(window);
        }
        if self.retries_left == 0 {
            self.passing = true;
            return Ok(window);
        }
        self.retries_left -= 1;
        self.pending.clear();
        Err(Rejected { share })
    }

    fn next_window(&self) -> Option<usize> {
        let limit = after_units(&self.pending, self.settings.window_units);
        let search = &self.pending[..limit.unwrap_or(self.pending.len())];
        first_sentence_end(search).or(limit)
    }

    /// 新串流還在逐字重複前文時先不放行：要看到不同的內容才知道重複到哪裡。
    /// 重複可能從前文開頭或後段任一個詞、子句的開頭開始，只要還可能是其中之一就繼續等。
    fn take_lead(&mut self, text: &str) -> Option<String> {
        let Some(lead) = self.lead.as_mut() else {
            return Some(text.to_string());
        };
        lead.buffer.push_str(text);
        let buffered = lead.buffer.trim_start();
        let tail = lead.sent.trim_end();
        if !buffered.is_empty()
            && repeat_starts(tail).any(|p| {
                let candidate = &tail[p..];
                candidate.starts_with(buffered) && buffered.len() <= candidate.len()
            })
        {
            return None;
        }
        let rest = strip_repeat(&lead.sent, &lead.buffer);
        self.lead = None;
        Some(rest)
    }
}

/// 前文中重複可能開始的位置：開頭，以及空白或標點之後。漢字詞沒有分隔，
/// 只從子句開頭算，避免把「想想」「看看」這類疊字當成重複。
fn repeat_starts(tail: &str) -> impl Iterator<Item = usize> + '_ {
    tail.char_indices().filter_map(move |(i, c)| {
        let starts = !c.is_whitespace()
            && tail[..i].chars().next_back().is_none_or(|prev| {
                prev.is_whitespace() || !(prev.is_alphanumeric() || is_cjk(prev))
            });
        starts.then_some(i)
    })
}

/// 去掉接續開頭重複的前文：重複的部分必須是前文從開頭或某個詞、子句開頭起的整段結尾，
/// 而且在接續裡停在詞的邊界上（`is` 不會吃掉 `isn't` 的前半）。
fn strip_repeat(sent: &str, continuation: &str) -> String {
    let trimmed = continuation.trim_start();
    let tail = sent.trim_end();
    let overlap = repeat_starts(tail)
        .map(|p| &tail[p..])
        .find(|repeated| {
            let in_word = |c: char| c.is_alphanumeric() && !is_cjk(c);
            trimmed.starts_with(repeated)
                && !(repeated.chars().next_back().is_some_and(in_word)
                    && trimmed[repeated.len()..]
                        .chars()
                        .next()
                        .is_some_and(in_word))
        })
        .map_or(0, str::len);
    let rest = trimmed[overlap..].trim_start();
    let needs_space = sent
        .chars()
        .last()
        .is_some_and(|c| !c.is_whitespace() && !is_cjk(c) && !"「『“«‘(（".contains(c))
        && rest
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() && !is_cjk(c));
    if needs_space {
        format!(" {rest}")
    } else {
        rest.to_string()
    }
}

/// `.` 後面緊接字母或數字時不算句尾（3.5、e.g.）；串流片段剛好停在 `.` 時還看不到下一個字，
/// 要等下一個字到了才知道是不是句尾。
fn is_sentence_end(text: &str, i: usize, c: char) -> bool {
    match c {
        '。' | '！' | '？' | '!' | '?' | '\n' => true,
        '.' => text[i + 1..]
            .chars()
            .next()
            .is_some_and(|next| !next.is_alphanumeric()),
        _ => false,
    }
}

fn first_sentence_end(text: &str) -> Option<usize> {
    let mut units = Units::default();
    for (i, c) in text.char_indices() {
        units.feed(c);
        if units.count >= MIN_UNITS && is_sentence_end(text, i, c) {
            let end = i + c.len_utf8();
            let spaces = text[end..].len() - text[end..].trim_start_matches([' ', '\t']).len();
            return Some(end + spaces);
        }
    }
    None
}

#[derive(Default)]
struct Units {
    count: usize,
    in_word: bool,
}

impl Units {
    fn feed(&mut self, c: char) -> bool {
        if is_cjk(c) {
            self.in_word = false;
            self.count += 1;
            return true;
        }
        if c.is_alphabetic() {
            let starts = !self.in_word;
            self.in_word = true;
            self.count += usize::from(starts);
            return starts;
        }
        // 詞中的撇號與連字號（don't、well-known）不斷詞
        if !(self.in_word && matches!(c, '\'' | '’' | '-')) {
            self.in_word = false;
        }
        false
    }
}

/// 要看到第 `n + 1` 個單位開始才切：最後一個詞可能還在串流中，不能切在詞中間。
fn after_units(text: &str, n: usize) -> Option<usize> {
    let mut units = Units::default();
    for (i, c) in text.char_indices() {
        if units.feed(c) && units.count == n + 1 {
            return Some(i);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZH: &str = "你把幻覺說成感受和因果不一致，那麼是什麼讓你相信選擇是被決定的呢？";
    const EN: &str =
        "You said free will is an illusion. What makes you believe our choices are caused?";
    const ES: &str =
        "Dices que la libertad es una ilusión. ¿Qué te hace pensar que todo está determinado?";

    fn settings() -> GuardSettings {
        GuardSettings::default()
    }

    #[test]
    fn the_expected_language_has_no_foreign_share() {
        assert_eq!(foreign_share("zh-TW", ZH).foreign, 0);
        assert_eq!(foreign_share("en", EN).foreign, 0);
        assert_eq!(foreign_share("es", ES).foreign, 0);
    }

    #[test]
    fn another_language_is_entirely_foreign() {
        assert!(foreign_share("en", ZH).ratio() > 0.99);
        assert!(foreign_share("zh-TW", EN).ratio() > 0.99);
        assert!(foreign_share("es", EN).ratio() > 0.99);
        assert!(foreign_share("en", ES).ratio() > 0.99);
    }

    #[test]
    fn simplified_characters_are_foreign_but_shared_ones_are_not() {
        assert!(foreign_share("zh-TW", "我们今天讨论到这里，谢谢你的思考。").exceeds(0.3));
        let tw = "台灣的皇后在里長家後面游泳，范先生只准我們占一個位置。";
        assert_eq!(foreign_share("zh-TW", tw).foreign, 0, "{tw}");
    }

    #[test]
    fn a_few_foreign_words_stay_under_the_threshold() {
        assert!(
            !foreign_share(
                "zh-TW",
                "你提到 free will，這個說法很有意思，那麼你認為它和責任有什麼關係呢？"
            )
            .exceeds(0.3)
        );
        assert!(
            !foreign_share(
                "en",
                "When you say 自由 you seem to mean being free from outside pressure."
            )
            .exceeds(0.3)
        );
    }

    #[test]
    fn a_hanzi_is_one_unit_and_an_alphabetic_word_is_one_unit() {
        let at = "這個問題很有趣 free will matters";
        let over = "這個問題很有趣 free will really matters";
        assert_eq!(
            foreign_share("zh-TW", at),
            Share {
                judged: 10,
                foreign: 3
            }
        );
        assert!(!foreign_share("zh-TW", at).exceeds(0.3));
        assert!(foreign_share("zh-TW", over).exceeds(0.3));
        assert_eq!(
            foreign_share("zh-TW", "想想想 categorical，123！").judged,
            4
        );
        for window in [
            "你提到 free will，這個說法很有意思，那麼你認",
            "你提到康德的定言令式（categorical imperative），那麼你認為",
        ] {
            assert!(foreign_share("zh-TW", window).ratio() < 0.2, "{window}");
        }
    }

    #[test]
    fn short_text_is_not_judged() {
        assert!(!foreign_share("en", "好的").exceeds(0.3));
        assert!(!foreign_share("zh-TW", "OK").exceeds(0.3));
        assert_eq!(foreign_share("fr", ZH), Share::default());
    }

    #[test]
    fn the_window_is_counted_in_units_not_characters() {
        let s = GuardSettings {
            window_units: 10,
            ..settings()
        };
        let mut m = Monitor::new("en", s);
        let first = m
            .push("You said free will is an illusion and that it means nothing to you")
            .passed;
        assert_eq!(first, "You said free will is an illusion and that it ");
        let mut m = Monitor::new("en", s);
        assert_eq!(
            m.push("You said free will is an illusion and that it")
                .passed,
            ""
        );
        let mut m = Monitor::new("zh-TW", s);
        assert_eq!(
            m.push("你說自由意志是一種幻覺而且").passed,
            "你說自由意志是一種幻"
        );
        let mut m = Monitor::new("en", settings());
        assert_eq!(m.finish_with(EN), Ok(EN.to_string()));
    }

    #[test]
    fn the_first_complete_sentence_is_checked_before_the_window_fills() {
        let mut m = Monitor::new("en", settings());
        assert_eq!(
            m.push("You said free will is an illusion. What makes")
                .passed,
            "You said free will is an illusion. "
        );
        let mut m = Monitor::new("en", settings());
        assert_eq!(m.push("Yes. It costs 3.5 dollars").passed, "");
    }

    #[test]
    fn monitor_rejects_a_window_that_switches_language_and_keeps_what_was_sent() {
        let mut m = Monitor::new("en", settings());
        let pushed = m.push(
            "You said justice matters most here, and that is an important point. 但是你有沒有想過，如果那五個人是罪犯呢？這樣還公平嗎？",
        );
        let sent = pushed.passed;
        assert_eq!(
            sent,
            "You said justice matters most here, and that is an important point. "
        );
        assert!(pushed.rejected.unwrap().share.ratio() > 0.9);
        m.begin_continuation(&sent);
        let mut out = m.push(&sent[..10]).passed;
        out += &m
            .push(&format!(
                "{}But what if those five people were criminals?",
                &sent[10..]
            ))
            .passed;
        out += &m.finish().passed;
        assert_eq!(out, "But what if those five people were criminals?");
    }

    #[test]
    fn continuation_overlapping_the_last_words_is_joined_without_repeating() {
        assert_eq!(
            strip_repeat("that is an important ", "important point. Why?"),
            "point. Why?"
        );
        assert_eq!(strip_repeat("an important point,", "and why?"), " and why?");
        assert_eq!(
            strip_repeat("你說得很清楚。", "那麼為什麼？"),
            "那麼為什麼？"
        );
    }

    #[test]
    fn after_the_retry_limit_the_monitor_passes_everything_through() {
        let s = GuardSettings {
            max_retries: 1,
            ..settings()
        };
        let mut m = Monitor::new("en", s);
        assert!(m.push(ZH).rejected.is_some());
        m.begin_continuation("");
        assert_eq!(m.finish_with(ZH), Ok(ZH.to_string()));
        assert!(m.gave_up());
    }

    #[test]
    fn zero_retries_passes_through_immediately() {
        let s = GuardSettings {
            max_retries: 0,
            ..settings()
        };
        let mut m = Monitor::new("en", s);
        assert_eq!(m.finish_with(ZH), Ok(ZH.to_string()));
    }

    #[test]
    fn the_threshold_is_configurable() {
        let mixed = "You said 正義很重要 but what about the five people?";
        let strict = GuardSettings {
            max_foreign_share: 0.3,
            ..settings()
        };
        let lenient = GuardSettings {
            max_foreign_share: 0.95,
            ..settings()
        };
        assert!(Monitor::new("en", strict).finish_with(mixed).is_err());
        assert!(Monitor::new("en", lenient).finish_with(mixed).is_ok());
    }

    #[test]
    fn settings_are_validated() {
        assert!(GuardSettings::default().validate().is_ok());
        for bad in [
            GuardSettings {
                window_units: 5,
                ..GuardSettings::default()
            },
            GuardSettings {
                max_foreign_share: 0.0,
                ..GuardSettings::default()
            },
            GuardSettings {
                max_foreign_share: 1.0,
                ..GuardSettings::default()
            },
            GuardSettings {
                max_retries: 6,
                ..GuardSettings::default()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_repeated_clause_streamed_in_small_pieces_is_shown_once() {
        let sent = "You said justice matters most here, and that is an important point. ";
        let mut m = Monitor::new("en", settings());
        m.begin_continuation(sent);
        let mut out = String::new();
        for piece in [
            "and that",
            " is an important point.",
            " But what if they were criminals?",
        ] {
            out += &m.push(piece).passed;
        }
        out += &m.finish().passed;
        assert_eq!(out, "But what if they were criminals?");
    }

    #[test]
    fn new_text_that_happens_to_match_the_last_characters_is_kept() {
        assert_eq!(
            strip_repeat("我們可以想想", "想想看別的例子"),
            "想想看別的例子"
        );
        assert_eq!(strip_repeat("The answer is", "isn't it?"), " isn't it?");
        assert_eq!(
            strip_repeat("你說得很清楚，我們可以想想", "我們可以想想看別的例子"),
            "看別的例子"
        );
    }

    #[test]
    fn a_period_at_the_end_of_a_piece_waits_for_the_next_character() {
        let mut m = Monitor::new("en", settings());
        assert_eq!(m.push("The price is about 3.").passed, "");
        assert_eq!(
            m.push("5 dollars. Is that fair?").passed,
            "The price is about 3.5 dollars. "
        );
        assert_eq!(m.finish().passed, "Is that fair?");
    }

    #[test]
    fn a_short_last_sentence_in_another_script_is_still_checked() {
        let mut m = Monitor::new("zh-TW", settings());
        assert!(m.push(ZH).rejected.is_none());
        assert!(m.push("谢谢。").rejected.is_none());
        assert!(m.finish().rejected.is_some());

        let mut m = Monitor::new("zh-TW", settings());
        m.push(ZH);
        m.push("謝謝。");
        assert_eq!(m.finish().passed, "謝謝。");

        // 拼音文字的短句偵測不可靠，仍然不判斷
        let mut m = Monitor::new("en", settings());
        m.push(EN);
        m.push(" ¿No?");
        assert!(m.finish().rejected.is_none());
    }

    impl Monitor {
        fn finish_with(&mut self, text: &str) -> Result<String, Rejected> {
            let first = self.push(text);
            if let Some(r) = first.rejected {
                return Err(r);
            }
            let last = self.finish();
            match last.rejected {
                Some(r) => Err(r),
                None => Ok(first.passed + &last.passed),
            }
        }
    }
}

//! AI 回覆的語言檢驗。
//!
//! 正文先放進緩衝區，寫完一個句子或累積滿一個視窗才計算非目標語言的占比，合格才送出；超過門檻時
//! 呼叫端中斷上游，帶著已送出的前半段請模型接著寫。接續次數用完就直接放行，不讓學生卡在錯誤畫面。
//!
//! 視窗與占比都以單位計算：漢字一字一個，英文、西班牙文這類拼音文字一個詞一個，標點、數字與空白
//! 不算，中文與拼音文字的視窗才包含差不多份量的內容。英文與西班牙文同為
//! 拉丁字母，由 `lingua` 判斷整個視窗的拉丁字母部分屬於哪一種。

use std::{borrow::Cow, sync::LazyLock};

use lingua::{Language, LanguageDetector, LanguageDetectorBuilder};

/// 少於這個單位數不判斷：短句偵測不可靠（`No` 在英文與西班牙文都成立）。
pub const MIN_UNITS: usize = 4;

/// 在 OpenCC 簡轉繁字表（`STCharacters.txt`，Apache-2.0）中以自己為繁體候選之一的字，繁體文字裡也是
/// 正確用字（台、后、里、范、游……）。由該字表產生，見 THIRD-PARTY-NOTICES。
const SHARED_HANZI: &str = "㐹万丑丰了于云亘仆仇价仿伙余佛佣俊修借僵克党冬准凌几凶出划刮制千升卜占卷厂厘只台叶吁吃合吊同后向周咨咸咽哄唇喂噪回困夫夸奸姜娘它家尸局岩岳巨布帘席干幸广庵弦彩征御志念恤愈愿戚才扎托扣折抵拐挂挨挽据搜斗旋昆暗曲朱朴杆杠杯杰松板极柜栗核梁欲沈沾泛注涂涌淀游漓熏玩璇症皂矩确私秋种筑系胄背胜胡腊腌膻致舍芸苔苹范荐蒙蔑虫蚝蜡蝎表谷跖辟适郁酸采里雕面";

/// CJK BMP 範圍（Ext-A 0x3400..=0x4DBF、基本區 0x4E00..=0x9FFF、相容區 0xF900..=0xFAFF）的簡體字位元表。
/// 啟動首次使用時一次由 `hanconv` + `SHARED_HANZI` 建置（~3.5 KB，常駐 L1 cache），
/// 把每字兩次 String 配置＋字典查詢降為單次 O(1) 位元測試。
struct SimplifiedBitset {
    /// 0x3400..=0x9FFF（27,648 字 = 432 個 u64，含中間少量非 CJK 區間以換取無分支索引）
    main: [u64; (0x9FFF - 0x3400 + 1) / 64],
    /// 0xF900..=0xFAFF（512 字 = 8 個 u64）
    compat: [u64; 512 / 64],
}

impl SimplifiedBitset {
    fn build() -> Self {
        let mut table = Self {
            main: [0u64; (0x9FFF - 0x3400 + 1) / 64],
            compat: [0u64; 512 / 64],
        };
        let mark_range = |start: u32, end: u32, bits: &mut [u64], base: u32| {
            for cp in start..=end {
                if let Some(c) = char::from_u32(cp)
                    && is_simplified_slow(c)
                {
                    let idx = (cp - base) as usize;
                    bits[idx >> 6] |= 1u64 << (idx & 63);
                }
            }
        };
        mark_range(0x3400, 0x4DBF, &mut table.main, 0x3400);
        mark_range(0x4E00, 0x9FFF, &mut table.main, 0x3400);
        mark_range(0xF900, 0xFAFF, &mut table.compat, 0xF900);
        table
    }

    #[inline]
    fn contains(&self, c: char) -> bool {
        let cp = c as u32;
        if (0x3400..=0x9FFF).contains(&cp) {
            let idx = (cp - 0x3400) as usize;
            return ((self.main[idx >> 6] >> (idx & 63)) & 1) != 0;
        }
        if (0xF900..=0xFAFF).contains(&cp) {
            let idx = (cp - 0xF900) as usize;
            return ((self.compat[idx >> 6] >> (idx & 63)) & 1) != 0;
        }
        is_simplified_slow(c)
    }
}

static SIMPLIFIED: LazyLock<SimplifiedBitset> = LazyLock::new(SimplifiedBitset::build);

#[cold]
fn is_simplified_slow(c: char) -> bool {
    if SHARED_HANZI.contains(c) {
        return false;
    }
    let mut buf = [0u8; 4];
    let s: &str = c.encode_utf8(&mut buf);
    hanconv::s2t(s) != s && hanconv::t2s(s) == s
}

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

#[inline]
fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FFFF}')
}

#[inline]
fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}')
}

#[inline]
fn is_simplified(c: char) -> bool {
    SIMPLIFIED.contains(c)
}

pub fn foreign_share(target: &str, text: &str) -> Share {
    let is_zh = match target {
        "zh-TW" => true,
        "en" | "es" => false,
        _ => return Share::default(),
    };
    let mut share = Share::default();
    let mut latin = String::new();
    let mut latin_words = 0;
    // 正在讀的詞：Some(true) 是拉丁字母詞，Some(false) 是其他文字（日文假名、韓文、西里爾字母……）
    let mut word: Option<bool> = None;
    let simplified = if is_zh { Some(&*SIMPLIFIED) } else { None };
    for c in text.chars() {
        if is_cjk(c) {
            word = None;
            share.judged += 1;
            if let Some(table) = simplified {
                if table.contains(c) {
                    share.foreign += 1;
                }
            } else {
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
                    if is_zh {
                        share.foreign += 1;
                    } else {
                        latin.push(' ');
                    }
                } else {
                    share.foreign += 1;
                }
            }
            if !is_zh && word == Some(true) {
                latin.push(c);
            }
            continue;
        }
        word = None;
    }
    if !is_zh && latin_words >= MIN_UNITS {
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
    scan_pos: usize,
    scan_units: Units,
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
            scan_pos: 0,
            scan_units: Units::default(),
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
            self.scan_pos = 0;
            self.scan_units = Units::default();
            out.passed = std::mem::take(&mut self.pending);
            return out;
        }
        let mut consumed = 0usize;
        let mut cur_scan_pos = self.scan_pos;
        let mut cur_scan_units = self.scan_units;
        loop {
            match next_window_in_from(
                &self.pending[consumed..],
                self.settings.window_units,
                cur_scan_pos,
                cur_scan_units,
            ) {
                Ok(cut) => {
                    let window_end = consumed + cut;
                    match judge_slice(
                        &self.target,
                        self.settings.max_foreign_share,
                        &mut self.retries_left,
                        &mut self.passing,
                        &self.pending[consumed..window_end],
                        false,
                    ) {
                        Ok(()) => {
                            out.passed.push_str(&self.pending[consumed..window_end]);
                            consumed = window_end;
                            cur_scan_pos = 0;
                            cur_scan_units = Units::default();
                        }
                        Err(rejected) => {
                            self.pending.clear();
                            self.scan_pos = 0;
                            self.scan_units = Units::default();
                            out.rejected = Some(rejected);
                            return out;
                        }
                    }
                    if self.passing {
                        out.passed.push_str(&self.pending[consumed..]);
                        self.pending.clear();
                        self.scan_pos = 0;
                        self.scan_units = Units::default();
                        return out;
                    }
                }
                Err((next_pos, next_units)) => {
                    self.scan_pos = next_pos;
                    self.scan_units = next_units;
                    break;
                }
            }
        }
        if consumed > 0 {
            if consumed == self.pending.len() {
                self.pending.clear();
                self.scan_pos = 0;
                self.scan_units = Units::default();
            } else {
                self.pending.drain(..consumed);
            }
        }
        out
    }

    pub fn finish(&mut self) -> Pushed {
        if let Some(lead) = self.lead.take() {
            let rest = strip_repeat(&lead.sent, &lead.buffer);
            self.pending.push_str(&rest);
        }
        self.scan_pos = 0;
        self.scan_units = Units::default();
        let window = std::mem::take(&mut self.pending);
        if window.is_empty() || self.passing {
            return Pushed {
                passed: window,
                rejected: None,
            };
        }
        match judge_slice(
            &self.target,
            self.settings.max_foreign_share,
            &mut self.retries_left,
            &mut self.passing,
            &window,
            true,
        ) {
            Ok(()) => Pushed {
                passed: window,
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
        self.scan_pos = 0;
        self.scan_units = Units::default();
        self.lead = Some(Lead {
            sent: sent.to_string(),
            buffer: String::new(),
        });
    }

    /// 新串流還在逐字重複前文時先不放行：要看到不同的內容才知道重複到哪裡。
    /// 重複可能從前文開頭或後段任一個詞、子句的開頭開始，只要還可能是其中之一就繼續等。
    fn take_lead<'a>(&mut self, text: &'a str) -> Option<Cow<'a, str>> {
        let Some(lead) = self.lead.as_mut() else {
            return Some(Cow::Borrowed(text));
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
        Some(Cow::Owned(rest))
    }
}

/// 回覆最後一段可能不足 [`MIN_UNITS`]（例如結尾的「谢谢。」）：漢字逐字判斷、不靠統計偵測，
/// 所以最後一段只要有漢字就照樣判斷；拼音文字的短句仍不判斷。
fn judge_slice(
    target: &str,
    max: f64,
    retries_left: &mut u32,
    passing: &mut bool,
    window: &str,
    last: bool,
) -> Result<(), Rejected> {
    let mut share = foreign_share(target, window);
    if last && share.judged < MIN_UNITS {
        let mut hanzi_judged = 0usize;
        let mut hanzi_foreign = 0usize;
        let is_zh = target == "zh-TW";
        let supported = matches!(target, "zh-TW" | "en" | "es");
        if supported {
            for c in window.chars() {
                if is_cjk(c) {
                    hanzi_judged += 1;
                    if !is_zh || is_simplified(c) {
                        hanzi_foreign += 1;
                    }
                }
            }
        }
        share = Share {
            judged: hanzi_judged,
            foreign: hanzi_foreign,
        };
        if share.judged == 0 || share.ratio() <= max {
            return Ok(());
        }
    } else if !share.exceeds(max) {
        return Ok(());
    }
    if *retries_left == 0 {
        *passing = true;
        return Ok(());
    }
    *retries_left -= 1;
    Err(Rejected { share })
}

/// 從 `(scan_pos, scan_units)` 接續掃描 `text`，同時找第一個句尾或達到 `window_units + 1` 的切點；
/// 若尚未出現切點，回傳 `Err((next_scan_pos, next_scan_units))` 供下一個串流片段接續（O(N)）。
fn next_window_in_from(
    text: &str,
    window_units: usize,
    scan_pos: usize,
    mut units: Units,
) -> Result<usize, (usize, Units)> {
    let mut resume_pos = scan_pos;
    let mut resume_units = units;
    for (rel_i, c) in text[scan_pos..].char_indices() {
        let i = scan_pos + rel_i;
        let units_before = units;
        let started = units.feed(c);
        if started && units.count == window_units + 1 {
            return Ok(i);
        }
        if units.count >= MIN_UNITS && is_sentence_end(text, i, c) {
            let end = i + c.len_utf8();
            let spaces = text[end..].len() - text[end..].trim_start_matches([' ', '\t']).len();
            return Ok(end + spaces);
        }
        if c == '.' && i + 1 == text.len() {
            return Err((i, units_before));
        }
        resume_pos = i + c.len_utf8();
        resume_units = units;
    }
    Err((resume_pos, resume_units))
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

#[derive(Debug, Default, Clone, Copy)]
struct Units {
    count: usize,
    in_word: bool,
}

impl Units {
    #[inline]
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

#[cfg(test)]
mod tests;

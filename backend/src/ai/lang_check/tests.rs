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

#[test]
fn simplified_bitset_matches_hanconv_across_cjk_samples() {
    for ch in [
        '们',
        '谢',
        '讨',
        '论',
        '台',
        '后',
        '里',
        '范',
        '游',
        '繁',
        '體',
        '電',
        '車',
        '倫',
        '理',
        '\u{3400}',
        '\u{4DBF}',
        '\u{4E00}',
        '\u{9FFF}',
        '\u{F900}',
        '\u{FAFF}',
        '\u{20000}',
    ] {
        assert_eq!(is_simplified(ch), is_simplified_slow(ch), "char {ch:?}");
    }
}

#[test]
fn incremental_monitor_matches_single_shot_across_char_splits() {
    let cases = [
        (
            "zh-TW",
            "你認為功利主義能解決電車難題嗎？如果改變規則會發生什麼事！最後再想想看。",
        ),
        (
            "en",
            "Why did you pick option 3.5 here? Consider whether fairness matters. Next point is about duty.",
        ),
        (
            "es",
            "¿Por qué eliges esta postura? Piensa en el valor 2.5 de la regla. Luego explica tu razón.",
        ),
    ];
    for (lang, text) in cases {
        let mut whole = Monitor::new(lang, GuardSettings::default());
        let mut whole_out = whole.push(text).passed;
        whole_out.push_str(&whole.finish().passed);

        let mut streamed = Monitor::new(lang, GuardSettings::default());
        let mut streamed_out = String::new();
        for ch in text.chars() {
            let mut buf = [0u8; 4];
            let p = streamed.push(ch.encode_utf8(&mut buf));
            assert!(p.rejected.is_none(), "lang={lang}");
            streamed_out.push_str(&p.passed);
        }
        let fin = streamed.finish();
        assert!(fin.rejected.is_none(), "lang={lang}");
        streamed_out.push_str(&fin.passed);

        assert_eq!(streamed_out, whole_out, "lang={lang}");
        assert_eq!(streamed_out, text, "lang={lang}");
    }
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

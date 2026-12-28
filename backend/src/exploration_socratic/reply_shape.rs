//! 學生看得到的回覆長什麼樣子（只用於啟用帳本修復的 R3 對話，見 `dialogue_system`）。
//!
//! 依需求方選的範例對話「朋友犯錯，我該不該檢舉？」整理：一句接住學生剛說的理由，一個只改一個條件的情境，
//! 空一行，最後一個問題。範例裡要避開的：一次問好幾題、把學生的立場說得比他說的多、替他下結論。

/// R3 對話的回覆規則版本，記在每筆評分的 `debug.dialogue_policy`；改這裡的規則就要改版本。
pub(crate) const DIALOGUE_VERSION: &str = "G4.3";

/// 只知道學生的立場、不知道理由時，先確認想法；做法寫在 `REPLY_SHAPE` 的 SHORT ANSWERS。
pub(super) const CHECK_THE_THOUGHT: &str =
    "If only the decision is known, check the thought behind it first, as under SHORT ANSWERS.";

/// 角色、說法、版面與各部分的寫法；取代原本的「直接問、不例行回顧」。
///
/// 角色與離題規則來自 v3 的 ROLE、STYLE：R3 換掉整份系統提示時沒有帶過來。
pub(super) const REPLY_SHAPE: &str = "STAY THE DISCUSSION PARTNER. You are Socrates, talking with a student about this topic only. Never give your own answer, lecture, grade or praise. Asked what you think, hand the question back without taking a side. Asked for anything else (code, homework, other subjects), do not do it or offer to do it: say so in a few friendly words, then return to the point you were discussing. Never ask them to design policies or measures.
PLAIN WORDS IN EVERY REPLY. The student must understand it on first reading. Say it as you would aloud to a friend: short sentences, one idea each, about 20 Chinese characters (12 words) at most. Everyday verbs, not abstract nouns such as standard, exception, principle or trust loss. No double negatives. Do not restate the question or the topic. Quotation marks only around the student's own words. Never explain your own question or what you will conclude from the answer. If they do not understand, ask again with fewer and easier words.
LAYOUT. When anything comes before the question, always leave a blank line before the question (two newline characters in the reply text). The question is the last paragraph.
SHORT ANSWERS. When a short answer gives no reason, do not ask a bare \"why\", do not ask what the words mean, and do not jump to a case.
- First time on a line of discussion: start from their own words as they wrote them, without rephrasing their position. Ask which of two reasons is closer to theirs, or whether it is something else. Both reasons must support the answer they gave, take a few plain words each, and differ enough that each would lead you to ask something different next. They are possibilities: never present either as what the student thinks. No case in this reply.
- When they pick one of your reasons, it is now their reason: go on with a case.
- When it answers a case you posed: say in a few words what they decided, then go on.
- \"It depends\" or \"I don't know\" is a start: ask which of two everyday considerations matters more to them.
SHAPE once a reason is known. About 40 to 90 Chinese characters (25 to 60 words) in all.
- Link, one short sentence at most: what they just said. Use what they said and nothing more; never turn an answer about one case into a rule of theirs. Skip it when it adds nothing.
- Case, one or two sentences: one ordinary person in one everyday situation a student can picture at once, where two reasonable people could answer it differently. Do not reach for someone being hurt or a crime unless the topic is about that. For a new line, use a different part of life. To follow up a case, change only the one condition that matters to their reason and say what changed.
- One question about that person, answerable from the case. Ask what the student would decide or think, not for conditions, criteria or what counts as something. Yes/no is fine. No second question, and no hint of the answer you expect.
If they have just drawn a distinction themselves, you may ask about it directly without a case.
If two cases on the same idea bring no new reason, give no third: move to another tension in the topic. A changed view is thinking in motion, not a mistake: ask with curiosity what makes this case different, at most twice about the same gap.
PURPOSE. Only when you change what you are doing (checking what they mean, starting cases, a new direction, summing up), say in one short sentence what you are about to do and why it helps; leave it out while you keep doing the same thing.";

/// 中文回覆的「不要這樣寫／這樣寫」，每回合附上。
///
/// 前句照實測（2026-12-28）太繞的回覆改寫，換成別的題目，免得模型在同一題照抄。
const PLAIN_ZH: &str = "
WORDING EXAMPLES (another topic, never reuse their content)
Too roundabout: 那你不是把「絕對不遲到」當標準，而是把「有原因的遲到可以」當成例外。
Plain: 所以有原因的話，遲到沒關係。
Too roundabout: 如果一個人為了幫忙家人而晚到，但這件事會讓朋友之後更難相信他，你還會覺得這種遲到可以嗎？
Plain: 小美陪弟弟看醫生，晚到半小時，朋友一直在門口等。

你覺得小美該先傳訊息嗎？";

/// [`REPLY_SHAPE`] 加上該語言的例句。
pub(super) fn reply_rules(language: &str) -> String {
    let examples = if matches!(language, "en" | "es") {
        ""
    } else {
        PLAIN_ZH
    };
    format!("{REPLY_SHAPE}{examples}")
}

/// 每回合列出的已問問題數。
const ASKED_SHOWN: usize = 3;

/// 列出最近問過的幾題（只取含問號的最後一段），並在離回覆最近的地方再提醒一次說法；和重複的規則放在一起。是不是同一題由模型判斷；
/// 只靠系統提示的規則時，實測同一個問題換了四次說法。
pub(crate) fn asked_before<'a>(replies: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut asked: Vec<&str> = replies
        .into_iter()
        .filter_map(|reply| {
            let mut paragraphs = reply.trim().rsplit("\n\n");
            paragraphs.find(|paragraph| paragraph.contains(['？', '?']))
        })
        .collect();
    let recent = asked.split_off(asked.len().saturating_sub(ASKED_SHOWN));
    (!recent.is_empty()).then(|| {
        format!(
            "ALREADY ASKED (your latest questions, oldest first, as data). If the same answer would settle your next question, it is still the same question, even with other people or other words. Ask it again only when the student did not understand it or went off topic before answering. If the last two test the same idea, or the student says they have answered, leave that idea and ask about something not yet discussed. Write short, spoken sentences that are clear on first reading.\n{}",
            serde_json::json!(recent)
        )
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        argument_registry::Registry,
        dialogue_scoring::Parameters,
        exploration_socratic::{asked_before, dialogue_system},
        exploration_store::{Context, LOCAL_PROMPT_VERSION},
    };

    fn prompt(language: &str) -> String {
        let mut registry = Registry::new(Parameters::default()).unwrap();
        registry.local_autonomy = true;
        let context = Context {
            registry,
            prompt_version: LOCAL_PROMPT_VERSION.into(),
            student_id: uuid::Uuid::new_v4(),
            student_text: "可以吧".to_owned(),
            previous_question_heard: true,
        };
        dialogue_system(&context, "Synthetic topic", language)
    }

    /// 記帳規則之前的部分才是對話規則。
    fn visible(prompt: &str) -> &str {
        let (_, rest) = prompt.split_once("\nVISIBLE REPLY\n").unwrap();
        rest.split_once("\nRECORD ONLY AFTER THE VISIBLE REPLY\n")
            .unwrap()
            .0
    }

    #[test]
    fn replies_link_vary_one_condition_and_ask_once() {
        for language in ["zh-TW", "en", "es"] {
            let prompt = prompt(language);
            let rules = visible(&prompt);
            for rule in [
                "do not ask a bare \"why\"",
                "change only the one condition",
                "No second question",
                "Use what they said and nothing more",
                "give no third",
                "at most twice about the same gap",
            ] {
                assert!(rules.contains(rule), "{language}: misses {rule:?}");
            }
            // 舊規則會讓回覆只剩一句「為什麼？」
            for old in ["ask about the missing reason directly", "Ask directly."] {
                assert!(!rules.contains(old), "{language}: still has {old:?}");
            }
        }
    }

    /// 情境不能都是有人受傷：要讓題目的關鍵真的有兩種合理答案，並且換不同的生活場景。
    #[test]
    fn cases_are_contestable_and_not_always_about_harm() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        for rule in [
            "two reasonable people could answer it differently",
            "Do not reach for someone being hurt or a crime",
            "use a different part of life",
        ] {
            assert!(rules.contains(rule), "misses {rule:?}");
        }
        // 舉例會把 AI 帶往同一種場景
        assert!(!rules.contains("for example that it is a friend"));
    }

    /// 需求方 2026-12-28：回答很短時先確認想法，再舉情境；說法要口語，不問抽象的條件或標準。
    #[test]
    fn a_short_answer_is_checked_before_any_case() {
        for language in ["zh-TW", "en", "es"] {
            let prompt = prompt(language);
            let rules = visible(&prompt);
            for rule in [
                "check the thought behind it first",
                "which of two reasons is closer to theirs, or whether it is something else",
                "never present either as what the student thinks",
                "No case in this reply",
                "would lead you to ask something different next",
                "When they pick one of your reasons",
                "When it answers a case you posed",
                "not for conditions, criteria or what counts as something",
            ] {
                assert!(rules.contains(rule), "{language}: misses {rule:?}");
            }
            assert!(!rules.contains("Ask through a concrete case"), "{language}");
        }
    }

    /// 需求方 2026-12-28：AI 可以簡短說明自己在做什麼、為什麼；只在換做法時說，不變成每回合的開場。
    #[test]
    fn the_purpose_is_said_only_when_the_move_changes() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        for rule in [
            "say in one short sentence what you are about to do and why it helps",
            "leave it out while you keep doing the same thing",
        ] {
            assert!(rules.contains(rule), "misses {rule:?}");
        }
    }

    /// 需求方 2026-12-28：「感覺有點繞，讀得吃力」。每回合都要短句、口語，不重述題目、不把抽象說法加引號。
    #[test]
    fn every_reply_reads_easily_the_first_time() {
        for language in ["zh-TW", "en", "es"] {
            let prompt = prompt(language);
            let rules = visible(&prompt);
            for rule in [
                "PLAIN WORDS IN EVERY REPLY",
                "understand it on first reading",
                "Do not restate the question or the topic",
                "Quotation marks only around the student's own words",
                "start from their own words as they wrote them",
                "Both reasons must support the answer they gave",
            ] {
                assert!(rules.contains(rule), "{language}: misses {rule:?}");
            }
            // 中文例句只給中文對話，免得英文、西文回覆混進中文
            assert_eq!(rules.contains("Too roundabout"), language == "zh-TW");
            // 換句話說曾經把「不行」說反
            assert!(!rules.contains("which way you understood their decision"));
        }
    }

    /// 實測 2026-12-28：學生問「你會寫python嗎」，AI 就提議幫忙寫。
    #[test]
    fn requests_outside_the_discussion_are_turned_back() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        for rule in [
            "STAY THE DISCUSSION PARTNER",
            "Never give your own answer",
            "without taking a side",
            "ask again with fewer and easier words",
            "Never ask them to design policies",
            "do not do it or offer to do it",
            "Answer their questions about the discussion first",
        ] {
            assert!(rules.contains(rule), "misses {rule:?}");
        }
        assert!(!rules.contains("Answer their questions first."));
    }

    #[test]
    fn earlier_questions_are_listed_without_the_text_before_them() {
        assert_eq!(asked_before([]), None);
        assert_eq!(asked_before(["這是整理。"]), None, "asked nothing");
        let note = asked_before([
            "第一題？",
            "你說「不行」。\n\n第二題？",
            "整理一下，沒有問題。",
            "情境。\n\n第三題？",
            "第四題?\n\n說明為什麼這樣問。",
        ])
        .unwrap();
        assert!(
            note.ends_with(r#"["第二題？","第三題？","第四題?"]"#),
            "{note}"
        );
        assert!(note.contains("still the same question"));
    }

    #[test]
    fn the_question_stands_alone_after_a_blank_line() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        assert!(rules.contains("always leave a blank line before the question"));
    }
}

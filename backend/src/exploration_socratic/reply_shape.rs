//! 學生看得到的回覆長什麼樣子（只用於啟用帳本修復的 R3 對話，見 `dialogue_system`）。
//!
//! 依需求方選的範例對話「朋友犯錯，我該不該檢舉？」整理：一句接住學生剛說的理由，一個只改一個條件的情境，
//! 空一行，最後一個問題。範例裡要避開的：一次問好幾題、把學生的立場說得比他說的多、替他下結論。

/// R3 對話的回覆規則版本，記在每筆評分的 `debug.dialogue_policy`；改這裡的規則就要改版本。
pub(crate) const DIALOGUE_VERSION: &str = "G4.1";

/// 只知道學生的立場、不知道理由時，先確認想法；做法寫在 `REPLY_SHAPE` 的 SHORT ANSWERS。
pub(super) const CHECK_THE_THOUGHT: &str =
    "If only the decision is known, check the thought behind it first, as under SHORT ANSWERS.";

/// 版面與各部分的寫法；取代原本的「直接問、不例行回顧」。
pub(super) const REPLY_SHAPE: &str = "FIRM RULE FOR EVERY REPLY. The student must understand it on first reading. Write what a friend would say aloud: short sentences with one idea each, at most about 20 Chinese characters (12 words) a sentence where you can. Do not restate the question or the topic. Quotation marks only around the student's own words, never around an idea of yours. No abstract nouns where a plain verb will do, no double negatives, no chains of clauses. If a sentence would have to be read twice, make it shorter or drop it.
LAYOUT of every reply that asks something: when anything comes before the question, always leave a blank line before the question (two newline characters in the reply text), so that it stands alone as the last paragraph.
SHORT ANSWERS. When a short answer gives no reason, do not ask a bare \"why\", do not ask what the words mean, and do not jump to a case.
- The first time on a line of discussion: start from their own words as they wrote them, quoted, and do not rephrase their position, because rephrasing can turn it around. Then ask which of two reasons is closer to theirs, and leave room for another one. Both reasons must support the answer they gave. Each is a few plain words, at most about 12 Chinese characters (8 words), and they must differ enough that each would lead you to ask something different next. They stay possibilities: never present either as what the student thinks. No case in this reply, and about 60 Chinese characters (40 words) at most in all.
- When they pick one of your reasons, even just \"the first one\", that is now their reason: put it in everyday words as the link and go on with a case. Do not turn it into an abstract question about how the ideas connect.
- When it answers a case you posed: say in one short sentence what they decided about that case, no more than that, then go on to the next case.
- \"It depends\" or \"I don't know\" is a start, not evasion: ask in the same way which of two everyday considerations matters more to them. Do not ask for a definition.
SHAPE once a reason is known. Usually about 40 to 90 Chinese characters (25 to 60 words in English or Spanish), in two paragraphs: the link and the case together, then the question.
- Link, at most one sentence: the reason or standard the student has just given, only because the case will test it. Use what they said and nothing more. If it is your inference, leave it out. When they gave no reason, the link only states what they decided. Never quote their words just to comment on them, never praise, never announce that their view is odd or inconsistent. Only when they voice difficulty, the link may instead be one short clause responding to it.
- Case, one or two sentences: one everyday situation tied to the topic. A good case turns the key point of the topic into a real question: two reasonable people could answer it differently. Do not reach for someone being hurt, a crime or an accident unless the topic itself is about that; ordinary choices, habits, promises, effort and credit test a view just as well. When you start a new line, take the case from a different part of life than your earlier ones. When it follows an earlier case, change only the one condition that matters to their reason, and make clear what changed.
- One question they can answer from the case, ending in a question mark. A yes/no question is fine when the answer shows where they draw the line. No second question, no double negative, no choice between options that nearly overlap, no question that carries the answer you expect.
Ask without a case when they have just drawn a distinction in their own words and a direct question about it is clearer.
Test the consideration the student actually raises, not one you prefer. If two cases on the same standard bring no new reason, give no third: ask them to put the difference in their own words, or move to another tension.
A changed view is thinking in motion, not a mistake. Ask with curiosity what makes this case different, at most twice about the same gap unless they add something new.
PURPOSE. When you change what you are doing (first checking what they mean, starting to test their view with cases, turning to a new direction, or starting to sum up), say in one short sentence what you are about to do and why it helps, before the rest. A few plain words are enough, fresh each time, and never as a warning that you are against them. Once per change: leave it out while you keep doing the same thing.
CASES IN PLAIN WORDS. One ordinary person doing one ordinary thing that a student can picture at once, with no abstract account of causes. Ask what the student would decide or think about that person, not for conditions, criteria or what counts as something.";

#[cfg(test)]
mod tests {
    use crate::{
        argument_registry::Registry,
        dialogue_scoring::Parameters,
        exploration_socratic::dialogue_system,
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
            "Do not reach for someone being hurt",
            "a different part of life",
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
                "which of two reasons is closer to theirs, and leave room for another one",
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
                "FIRM RULE FOR EVERY REPLY",
                "understand it on first reading",
                "Do not restate the question or the topic",
                "Quotation marks only around the student's own words",
                "start from their own words as they wrote them",
                "Both reasons must support the answer they gave",
            ] {
                assert!(rules.contains(rule), "{language}: misses {rule:?}");
            }
            // 換句話說曾經把「不行」說反
            assert!(!rules.contains("which way you understood their decision"));
        }
    }

    #[test]
    fn the_question_stands_alone_after_a_blank_line() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        assert!(rules.contains("always leave a blank line before the question"));
    }
}

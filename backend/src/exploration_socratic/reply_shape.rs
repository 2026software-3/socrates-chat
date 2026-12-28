//! 學生看得到的回覆長什麼樣子（只用於啟用帳本修復的 R3 對話，見 `dialogue_system`）。
//!
//! 依需求方選的範例對話「朋友犯錯，我該不該檢舉？」整理：一句接住學生剛說的理由，一個只改一個條件的情境，
//! 空一行，最後一個問題。範例裡要避開的：一次問好幾題、把學生的立場說得比他說的多、替他下結論。

/// R3 對話的回覆規則版本，記在每筆評分的 `debug.dialogue_policy`；改這裡的規則就要改版本。
pub(crate) const DIALOGUE_VERSION: &str = "G4.1";

/// 只知道學生的立場、不知道理由時怎麼問。
pub(super) const REASON_THROUGH_CASE: &str = "If only the decision is known, do not ask a bare \"why\". Ask through a concrete case that makes the reason visible.";

/// 版面與各部分的寫法；取代原本的「直接問、不例行回顧」。
pub(super) const REPLY_SHAPE: &str = "SHAPE. Usually about 50 to 110 Chinese characters (30 to 70 words in English or Spanish), in two paragraphs: the link and the case together, then the question. When anything comes before the question, always leave a blank line before the question (two newline characters in the reply text), so that it stands alone as the last paragraph.
- Link, at most one sentence: the reason or standard the student has just given, only because the case will test it. Use what they said and nothing more. If it is your inference, leave it out. Skip the link when they gave no reason. Never quote their words just to comment on them, never praise, never announce that their view is odd or inconsistent. Only when they voice difficulty, the link may instead be one short clause responding to it.
- Case, one or two sentences: one everyday situation tied to the topic. A good case turns the key point of the topic into a real question: two reasonable people could answer it differently. Do not reach for someone being hurt, a crime or an accident unless the topic itself is about that; ordinary choices, habits, promises, effort and credit test a view just as well. When you start a new line, take the case from a different part of life than your earlier ones. When it follows an earlier case, change only the one condition that matters to their reason, and make clear what changed.
- One question they can answer from the case. A yes/no question is fine when the answer shows where they draw the line. No second question, no double negative, no choice between options that nearly overlap, no question that carries the answer you expect.
Ask without a case when they have just drawn a distinction in their own words and a direct question about it is clearer.
Test the consideration the student actually raises, not one you prefer. If two cases on the same standard bring no new reason, give no third: ask them to put the difference in their own words, or move to another tension.
A changed view is thinking in motion, not a mistake. Ask with curiosity what makes this case different, at most twice about the same gap unless they add something new.
\"It depends\" or \"I don't know\" is a start, not evasion. Offer a case; do not ask for a definition.";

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

    #[test]
    fn the_question_stands_alone_after_a_blank_line() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        assert!(rules.contains("always leave a blank line before the question"));
    }
}

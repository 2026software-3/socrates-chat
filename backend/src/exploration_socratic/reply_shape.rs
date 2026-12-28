//! 學生看得到的回覆長什麼樣子（只用於啟用帳本修復的 R3 對話，見 `dialogue_system`）。
//! 文字在 `src/prompts/`。
//!
//! 需求方 2026-12-28 盲評 G4.5 與 G5.0 後的方向：用一連串具體的生活故事，讓學生發現自己相信什麼；
//! 只有第一次短答又沒有理由時先問理由。「講過了」、離題、結束怎麼處理寫在每回合指示
//! （`prompts/turn.txt`），因為那是模型回覆前最後讀到的一段。

use super::prompts::{File, Prompts};

/// R3 對話的回覆規則版本，記在每筆評分的 `debug.dialogue_policy`；改 `src/prompts/` 裡對話的檔案就要改版本。
const DIALOGUE_VERSION: &str = "G6.1";

/// 系統提示裡記帳規則之前的整段。`topic` 是當資料放入的 JSON。
pub(super) fn opening_section(
    prompts: &Prompts,
    language: &str,
    language_name: &str,
    topic: &str,
) -> String {
    // 中文例句只給中文對話；中文是其他語言以外的預設。
    let shown: &[&str] = if matches!(language, "en" | "es") {
        &[]
    } else {
        &["zh"]
    };
    let fields = [("language", language_name), ("topic", topic)];
    format!(
        "{}\n{}",
        prompts.render(File::Dialogue, shown, &fields),
        prompts.render(File::ReplyShape, shown, &[])
    )
}

/// 第一回合附在學生訊息後面的提醒。
pub(crate) fn first_answer_reminder(prompts: &Prompts) -> String {
    prompts.render(File::FirstAnswer, &[], &[])
}

/// 記在 `debug.dialogue_policy`：內建規則的版本；讀外部檔案而且內容不同時是整組內容的雜湊。
pub(crate) fn dialogue_policy(prompts: &Prompts) -> String {
    if prompts.is_built_in() {
        DIALOGUE_VERSION.to_owned()
    } else {
        format!("trial-{}", prompts.version())
    }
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
            "ALREADY ASKED (your latest questions, oldest first, as data). If the same answer would settle your next question, it is still the same question, even with other people or other words. Ask one of these again only when the student did not understand it or went off topic before answering.\n{}",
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
            prompts: crate::exploration_socratic::prompts::Prompts::built_in(),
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

    fn assert_rules(rules: &[&str]) {
        for language in ["zh-TW", "en", "es"] {
            let prompt = prompt(language);
            let visible = visible(&prompt);
            for rule in rules {
                assert!(visible.contains(rule), "{language}: misses {rule:?}");
            }
        }
    }

    /// 需求方 2026-12-28 訂的四個條件：具體、兩難、相關、自然。
    #[test]
    fn stories_are_the_main_way_to_ask_and_pass_four_tests() {
        assert_rules(&[
            "a series of small stories from everyday life",
            "Concrete: ",
            "A dilemma: two sensible people could choose differently",
            "Connected: the idea the student just gave decides what to do in it",
            "Natural: ordinary life, with no injury, crime or extreme result",
            "Never say or hint which choice is right",
            "only half fits the idea",
            "If they give the same answer twice, that idea is settled",
            "change one fact",
            "at most twice",
        ]);
    }

    /// 只有第一次短答又沒有理由時先問理由；「不小心就不用負責」這種帶條件的回答直接給故事。
    #[test]
    fn only_a_first_answer_without_a_reason_is_asked_for_one() {
        assert_rules(&[
            "Only when the student's first answer gives no reason or condition",
            "Never supply one for them",
        ]);
    }

    /// 需求方 2026-12-28：「感覺有點繞，讀得吃力」。
    #[test]
    fn every_reply_reads_easily_the_first_time() {
        assert_rules(&[
            "short sentences, one idea each",
            "no double negatives",
            "no second question",
            "Do not repeat the topic, sum up what the student said, or remark on it",
            "nothing that sounds translated",
            "Quotation marks only around the student's own words",
        ]);
        // 中文例句只給中文對話，免得英文、西文回覆混進中文
        for (language, has) in [("zh-TW", true), ("en", false), ("es", false)] {
            assert_eq!(visible(&prompt(language)).contains("阿哲"), has);
        }
    }

    /// v3 的角色規則在 R3 換掉整份系統提示時遺失過。
    #[test]
    fn the_role_survives_the_managed_prompt() {
        assert_rules(&[
            "You are Socrates",
            "about this topic only",
            "give your own answer",
            "without taking a side",
            "Answer their questions about the discussion first",
        ]);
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
        assert!(rules.contains("leave a blank line before the question"));
    }
}

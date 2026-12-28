//! 學生看得到的回覆長什麼樣子（只用於啟用帳本修復的 R3 對話，見 `dialogue_system`）。
//! 文字在 `src/prompts/`。
//!
//! 需求方 2026-12-28 盲評 G4.5 與 G5.0 後的方向：用一連串具體的生活故事，讓學生發現自己相信什麼；
//! 只有第一次短答又沒有理由時先問理由。「講過了」、離題、結束怎麼處理寫在每回合指示
//! （`prompts/turn.txt`），因為那是模型回覆前最後讀到的一段。
//!
//! G6.1 實測失敗：故事都變成「先做哪一件事」，和題目、學生的理由無關，也沒說為什麼要講這個故事。
//! 起因是例句示範了那種選擇題，又禁止在故事前說任何話。G6.2 起問句問的是題目裡的那個判斷。

use super::prompts::{File, Prompts};

/// R3 對話的回覆規則版本，記在每筆評分的 `debug.dialogue_policy`；改 `src/prompts/` 裡對話的檔案就要改版本。
const DIALOGUE_VERSION: &str = "G6.2.3";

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

/// 學生這則訊息講到概念庫裡的名稱時，附上那一條與怎麼用。
pub(crate) fn concept_note(prompts: &Prompts, concept: &crate::concepts::Concept) -> String {
    prompts.render(File::Concept, &[], &[("concept", &concept.entry())])
}

/// 記在 `debug.dialogue_policy`：內建規則的版本；讀外部檔案而且內容不同時是整組內容的雜湊。
pub(crate) fn dialogue_policy(prompts: &Prompts) -> String {
    if prompts.is_built_in() {
        DIALOGUE_VERSION.to_owned()
    } else {
        format!("trial-{}", prompts.version())
    }
}

/// 每回合最後再放一次題目：系統提示離學生的回答太遠，實測故事會愈講愈偏。
/// 題目由教師填寫，當資料放入。收尾的回覆不出故事也不提問，只放題目。
pub(crate) fn topic_reminder(title: &str, opening_question: Option<&str>, closing: bool) -> String {
    let topic = serde_json::json!({ "title": title, "opening_question": opening_question });
    if closing {
        return format!("THE TOPIC (data) {topic}");
    }
    format!(
        "THE TOPIC (data) {topic}\nWhatever story you tell, its question must ask for a judgment about this topic, using what the student has said about it."
    )
}

fn question_in(reply: &str) -> Option<&str> {
    let mut paragraphs = reply.trim().rsplit("\n\n");
    paragraphs.find(|paragraph| paragraph.contains(['？', '?']))
}

/// AI 已經有一則沒有提問的回覆，也就是總結或收尾過。
pub(crate) fn closed_before<'a>(mut replies: impl Iterator<Item = &'a str>) -> bool {
    replies.any(|reply| question_in(reply).is_none())
}

/// AI 最近問的那一題（只取問題那一段）。
pub(crate) fn last_question<'a>(
    replies: impl DoubleEndedIterator<Item = &'a str>,
) -> Option<&'a str> {
    replies.rev().find_map(question_in)
}

/// 每回合列出的已問問題數。
const ASKED_SHOWN: usize = 3;

/// 列出最近問過的幾題（只取含問號的最後一段），並在離回覆最近的地方再提醒一次說法；和重複的規則放在一起。是不是同一題由模型判斷；
/// 只靠系統提示的規則時，實測同一個問題換了四次說法。
pub(crate) fn asked_before<'a>(replies: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut asked: Vec<&str> = replies.into_iter().filter_map(question_in).collect();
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
    fn stories_test_the_students_idea_about_the_topic() {
        assert_rules(&[
            "Connected: the student's own idea and the topic's judgment are both needed",
            "A choice about which thing to do first is not such a story",
            "A dilemma: two sensible people could judge it differently",
            "Concrete and natural",
            "Not what the student would do",
            "gave the same answer twice, that idea is settled",
            "at most twice",
        ]);
    }

    /// G6.1 拿掉說明後，學生不知道為什麼要聽這個故事。
    #[test]
    fn every_story_comes_with_its_purpose() {
        assert_rules(&["Why this story: one short sentence", "in their own words"]);
    }

    #[test]
    fn the_topic_is_repeated_as_data() {
        let note = super::topic_reminder("自由意志", Some("還要負責嗎？"), false);
        assert!(
            note.contains(r#""opening_question":"還要負責嗎？""#),
            "{note}"
        );
    }

    /// 只有第一次短答又沒有理由時先問理由；「不小心就不用負責」這種帶條件的回答直接給故事。
    #[test]
    fn only_a_first_answer_without_a_reason_is_asked_for_one() {
        assert_rules(&[
            "Only when the student's first answer gives no reason or condition",
            "Never supply a reason they did not give",
        ]);
    }

    /// 需求方 2026-12-28：「感覺有點繞，讀得吃力」。
    #[test]
    fn every_reply_reads_easily_the_first_time() {
        assert_rules(&[
            "one idea in each sentence",
            "nothing that sounds translated",
            "no double negatives",
            "no second question",
            "Not praise and not a remark on how they think",
            "Quotation marks only around the student's own words",
        ]);
        // 中文例句只給中文對話，免得英文、西文回覆混進中文
        for (language, has) in [("zh-TW", true), ("en", false), ("es", false)] {
            assert_eq!(visible(&prompt(language)).contains("小婷"), has);
        }
    }

    /// v3 的角色規則在 R3 換掉整份系統提示時遺失過。
    #[test]
    fn the_role_survives_the_managed_prompt() {
        assert_rules(&[
            "You are Socrates",
            "about this topic only",
            "or give your own answer",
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
        assert!(rules.contains("Leave a blank line before the question"));
    }
}

//! 學生看得到的回覆長什麼樣子（只用於啟用帳本修復的 R3 對話，見 `dialogue_system`）。
//! 文字在 `src/prompts/`。
//!
//! 需求方 2026-12-28 盲評 G4.5 與 G5.0 後的方向：用一連串具體的生活故事，讓學生發現自己相信什麼；
//! 只有第一次短答又沒有理由時先問理由。「講過了」、離題、結束怎麼處理寫在每回合指示
//! （`prompts/turn.txt`），因為那是模型回覆前最後讀到的一段。
//!
//! G6.1 實測失敗：故事都變成「先做哪一件事」，和題目、學生的理由無關，也沒說為什麼要講這個故事。
//! 起因是例句示範了那種選擇題，又禁止在故事前說任何話。G6.2 改成每題都問題目裡的那個判斷。
//!
//! 2026-12-28 盲選：G6.2 還沒檢驗學生的理由就跳到責任，也常只換人物不換條件。G6.3 先檢驗理由本身，
//! 再接回題目。
//! 需求方實測 G6.2 配 gpt-5.4 後補充：學生已確認的標準要施壓而不是再確認，前後答案不一致時先擺在一起問。
//!
//! 三個模型各聊完一整場後（同日）：「AI 已經很會出哲學題目了，卻還不太會跟學生一起做哲學」。G7.0 照需求方的
//! 流程排順序：先處理糾正與質疑，再深入學生自己帶來的觀點或典故，再比較前後觀點，再整理，最後才出新例子。
//! G7.0 在 Luna 上會解釋玩笑、略過典故、把「我的想法」聽成在說 AI；G7.1 補這幾點。

use super::prompts::{File, Prompts};

/// R3 對話的回覆規則版本，記在每筆評分的 `debug.dialogue_policy`；改 `src/prompts/` 裡對話的檔案就要改版本。
const DIALOGUE_VERSION: &str = "G7.1";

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

/// 每回合最後再放一次題目：系統提示離學生的回答太遠，實測會愈講愈偏。
/// 題目由教師填寫，當資料放入。
pub(crate) fn topic_reminder(title: &str, opening_question: Option<&str>) -> String {
    format!(
        "THE TOPIC (data) {}\nStay on this topic through the student's own reason: examine that reason first, then ask what it means for the opening question.",
        serde_json::json!({ "title": title, "opening_question": opening_question })
    )
}

fn question_in(reply: &str) -> Option<&str> {
    let mut paragraphs = reply.trim().rsplit("\n\n");
    paragraphs.find(|paragraph| paragraph.contains(['？', '?']))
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

    /// 需求方 2026-12-28 聊完三個模型後的流程圖：新例子是最後的選擇。
    #[test]
    fn the_students_own_material_comes_before_a_new_case() {
        assert_rules(&[
            "take the first move that fits",
            "1. They correct you or doubt your question",
            "2. They bring something of their own",
            "with no new person or story",
            "take the one that changes or goes against what they said before",
            "3. What they say now sits differently from an earlier view",
            "do not call it a contradiction",
            "4. Their last answers have settled something",
            "5. Only when none of these fits, use a case",
            "one single condition changed",
        ]);
    }

    /// 學生提到沙特不代表認同他；不確定的典故不裝懂。
    #[test]
    fn an_allusion_is_used_but_not_pinned_on_the_student() {
        assert_rules(&[
            "take it up in the reply by name, never pass over it",
            "never explain it, judge it or ask what is funny",
            "not something you did",
            "if not, ask what they mean by it",
            "never tell them which school they belong to",
        ]);
        // 模型會照抄例子，所以規則不點名任何典故，實測對話裡的更不行
        for name in ["沙特", "存在與虛無", "拉普拉斯", "Sartre", "Laplace"] {
            assert!(!prompt("zh-TW").contains(name), "names {name}");
        }
    }

    /// 盲選指出只換人物不換條件、混用自由與責任；Terra 那場把「他是....」當成同意。
    #[test]
    fn a_question_tests_the_idea_they_spoke_of() {
        assert_rules(&[
            "the same condition with new people is the same question",
            "Or change what is judged",
            "A short answer keeps the subject they have been talking about",
            "An unfinished answer",
            "never swap it for another unnoticed",
            "Not what the student would do",
            "a bare \"yes\", covers only that case",
        ]);
    }

    /// 需求方 2026-12-28 喜歡「表示理解、闡述策略」；故事則「並非每輪回覆的必要結構」。
    /// G6.1 拿掉說明後，學生不知道為什麼要問這個。
    #[test]
    fn every_question_comes_with_its_purpose_but_not_always_a_story() {
        assert_rules(&[
            "1. Understanding: one short sentence",
            "say how you read it so that they can correct you",
            "2. Purpose: one short sentence",
            "3. Question: leave a blank line before it",
            "A story is a tool, not a part of every reply",
            "never reads like a form",
            "It is a statement, not a question",
            "never whether something changes their view",
        ]);
    }

    #[test]
    fn the_topic_is_repeated_as_data() {
        let note = super::topic_reminder("自由意志", Some("還要負責嗎？"));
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
        assert!(rules.contains("leave a blank line before it"));
    }
}

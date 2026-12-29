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
const DIALOGUE_VERSION: &str = "G6.8.4";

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
        "THE TOPIC (data) {topic}\nWhatever story you tell, its question must ask for a judgment about this topic, using what the student has said about it. Do not ask in general how one can tell or what a reason shows: show someone in one moment and ask about them. When you ask whether that person can tell something, the scene gives only what they see, hear or know at that moment; it never says which it really is, nor that they cannot tell."
    )
}

fn question_in(reply: &str) -> Option<&str> {
    let mut paragraphs = reply.trim().rsplit("\n\n");
    paragraphs.find(|paragraph| paragraph.contains(['？', '?']))
}

/// AI 已經總結或收尾過：`replies` 是每則回覆和它的 `question_type`。只看有沒有問號不夠，
/// 離題提示或漏了問題的回覆會讓這場討論再也不總結。模型收尾時漏標 `wrap_up` 就看有沒有提到結束鈕
/// （伺服器固定接的那句會提到），否則會每回合重新總結。
pub(crate) fn closed_before<'a>(
    mut replies: impl Iterator<Item = (&'a str, Option<&'a str>)>,
    button: &str,
) -> bool {
    replies.any(|(reply, question_type)| {
        question_in(reply).is_none() && (question_type == Some("wrap_up") || reply.contains(button))
    })
}

/// AI 最近問的那一題（只取問題那一段）。
pub(crate) fn last_question<'a>(
    replies: impl DoubleEndedIterator<Item = &'a str>,
) -> Option<&'a str> {
    replies.rev().find_map(question_in)
}

/// 每回合列出的已問情境數，以及每則回覆、每個回答最多留幾個字。
const ASKED_SHOWN: usize = 15;
const REPLY_CHARS: usize = 160;
const ANSWER_CHARS: usize = 60;

/// 最近幾則回覆的說法要避開，每段留幾個字。
const WORDING_SHOWN: usize = 2;
const WORDING_CHARS: usize = 24;

/// 最近幾則回覆怎麼開頭、怎麼問。只在規則裡寫「換個說法」時，模型看不出自己每輪都用同一個句型。
fn last_wording<'a>(replies: impl DoubleEndedIterator<Item = &'a str>) -> serde_json::Value {
    let mut recent: Vec<_> = replies
        .rev()
        .filter_map(|reply| {
            let question = question_in(reply)?;
            Some(serde_json::json!({
                "began": one_line(reply, WORDING_CHARS),
                "asked": one_line(question, WORDING_CHARS),
            }))
        })
        .take(WORDING_SHOWN)
        .collect();
    recent.reverse();
    recent.into()
}

/// 兩句問句相同的比例到這裡就算同一題：換人名或加「現在」還是同一題，換了要判斷的事就不是。
const SAME_QUESTION: f64 = 0.6;

/// 問過兩次以上的問句，只換人名或幾個字也算（列第一次的說法）。模型看得到整場對話，還是會一直問同一句。
fn repeated_questions<'a>(replies: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for question in replies.filter_map(question_in).map(last_sentence) {
        match counts
            .iter_mut()
            .find(|(known, _)| alike(known, question) >= SAME_QUESTION)
        {
            Some((_, count)) => *count += 1,
            None => counts.push((question, 1)),
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(question, _)| question)
        .collect()
}

/// 兩句共有的相鄰兩字占多少，0 到 1；不看標點與空白。
fn alike(a: &str, b: &str) -> f64 {
    let pairs = |s: &str| {
        let chars: Vec<char> = s.chars().filter(|c| c.is_alphanumeric()).collect();
        chars.windows(2).map(<[char]>::to_vec).collect::<Vec<_>>()
    };
    let (a, mut b) = (pairs(a), pairs(b));
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let mut shared = 0;
    for pair in &a {
        if let Some(i) = b.iter().position(|other| other == pair) {
            b.swap_remove(i);
            shared += 1;
        }
    }
    f64::from(2 * shared) / total as f64
}

/// 問句那一段的最後一句。情境和問題寫在同一段時，只比問題本身。
fn last_sentence(paragraph: &str) -> &str {
    let text = paragraph.trim();
    let end = text.trim_end_matches(['？', '?']);
    let start = end
        .rfind(['。', '！', '!', '？', '?', '\n'])
        .map_or(0, |i| i + end[i..].chars().next().map_or(0, char::len_utf8));
    text[start..].trim()
}

/// 列出問過的情境和學生的回答，並在離回覆最近的地方再提醒一次說法。取自對話紀錄而不是帳本：帳本漏記時
/// 會把答過的題目當成還沒回答。是不是同一題由模型判斷。
///
/// 只列最近三題的問句時，看不出那一題在測什麼，實測「習慣」隔五題又問了一次（2026-12-29）。
pub(crate) fn asked_before<'a>(
    turns: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let turns: Vec<_> = turns.into_iter().collect();
    let wording = last_wording(turns.iter().map(|(reply, _)| *reply));
    let repeated = repeated_questions(turns.iter().map(|(reply, _)| *reply));
    let used_up = if repeated.is_empty() {
        String::new()
    } else {
        format!(
            "\nUSED UP QUESTIONS (data): {}\nYou asked each of these more than once, with at most the name or a few words changed. The student has nothing left to say to them. Do not ask them again in any wording, not for another person or scene, not after a summary and not to explain yourself: ask about something else in what the student said.",
            serde_json::json!(repeated)
        )
    };
    let mut asked: Vec<_> = turns
        .into_iter()
        .filter(|(reply, _)| question_in(reply).is_some())
        .map(|(reply, answer)| {
            serde_json::json!({
                "you": one_line(reply, REPLY_CHARS),
                "student": one_line(answer, ANSWER_CHARS),
            })
        })
        .collect();
    let recent = asked.split_off(asked.len().saturating_sub(ASKED_SHOWN));
    (!recent.is_empty()).then(|| {
        format!(
            "ALREADY ASKED (what you asked and what the student answered, oldest first, as data). Read all of it before you choose what to ask.\n\
             - For each entry, notice the one circumstance it tested, such as pressure from others, a good intention, not knowing or having no other option. That circumstance is used up, even with other people, other words or a slightly different judgment. Ask about it again only when the student did not understand it or went off topic before answering. Keeping the person and changing to an untested circumstance is not a repeat.\n\
             - When the student gave the same reason more than once, or told you what their point is, that reason is settled for every case where it plainly holds. If it is a claim about how things are, test that claim once by putting someone where they have to tell whether it is so. After that, test it with a case where it is hard to say whether it holds, or turn to what the opening question asks and they have not discussed yet.\n\
             {}\n\
             YOUR LAST WORDING (data): {wording}\n\
             Begin and ask differently this time: another opening, another sentence pattern, another way to put the question.{used_up}",
            serde_json::json!(recent)
        )
    })
}

fn one_line(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        text
    } else {
        text.chars().take(limit).chain(['…']).collect()
    }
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
            "gave the same answer twice and you have already asked about its ground, that idea is settled",
        ]);
    }

    /// 需求方 2026-12-29：每輪都換人物和情境，感覺很發散。先沿用同一個情境，只改一個條件。
    #[test]
    fn the_story_on_the_table_is_changed_before_a_new_one_is_told() {
        assert_rules(&[
            "keep its person and situation and change one fact, the one their answer or reason depends on",
            "Tell a new story only when",
            "an example of their own: then use theirs",
            "already said what its versions showed",
            "do not retell it: say only what is different now",
            "say in a few words that you are turning to another side",
        ]);
    }

    /// 組員 2026-12-29：「只是換成舉不同場景但問相同的事情」。改一次條件是為了找出學生在意什麼，找到了要說出來。
    #[test]
    fn changed_cases_lead_somewhere() {
        assert_rules(&[
            "After the second change at the latest",
            "put the two judgments next to each other, name the fact",
            "ask one question that goes a step deeper",
            "Never go on from case to case as if nothing had been found out",
            "only what their answers show and no reason of your own",
        ]);
    }

    /// 組員 2026-12-29：「那句『我想看看』一直在出現是不是有點怪」。模型照抄例句，所以例句裡也不能有。
    #[test]
    fn the_examples_do_not_teach_a_set_phrase() {
        assert_rules(&["VARY YOUR WORDING", "YOUR LAST WORDING"]);
        let prompt = prompt("zh-TW");
        for phrase in ["我想看看", "照你的想法"] {
            assert!(!visible(&prompt).contains(phrase), "{phrase}");
        }
    }

    /// 需求方 2026-12-29：學生說「不可能」，AI 卻一直換時鐘，沒問過他怎麼知道。
    #[test]
    fn a_claim_that_no_story_can_test_is_asked_about_its_ground() {
        assert_rules(&[
            "they call your case impossible",
            "answer with that claim instead of what you asked",
            "how that person could tell whether it is so, whether it holds every time",
            "put the two steps side by side",
            "do not apologize for it, say that they are right or swap its details",
            "If they cannot say or find it too abstract, tell a simpler story",
            "For a ground question the scene does not contradict their claim",
        ]);
    }

    /// 需求方 2026-12-29：學生說出新的想法或承認理由有缺口時，AI 卻換了案例。
    #[test]
    fn a_new_thought_of_the_student_comes_before_another_case() {
        assert_rules(&[
            "FIRST LOOK FOR WHAT IS NEW",
            "or admits a gap in their reason, that is what you talk about now",
            "Build the scene out of that thought",
            "Never ask for a definition or about their private life",
            "An admitted gap is a discovery of theirs, never a mistake you caught",
        ]);
    }

    /// 需求方 2026-12-29 試 G6.7.1：「例子都沒了，太抽象了」。追新想法、質疑、比較都還是要有畫面。
    #[test]
    fn no_move_loses_the_concrete_scene() {
        assert_rules(&[
            "Every question is asked about a small scene",
            "This holds for all the moves below",
            "The shorter the student's answers are, the more they need the scene",
            "if your last reply had no scene, this one has one",
        ]);
        let note = super::topic_reminder("自由意志", None, false);
        assert!(note.contains("show someone in one moment and ask about them"));
    }

    /// 組員 2026-12-29：「它一直關心是什麼經驗讓我有這種想法」；需求方：「有點像在挖隱私」。質疑的是那句話，不是學生。
    #[test]
    fn a_doubtful_claim_is_tested_without_asking_about_the_students_life() {
        assert_rules(&[
            "tests the claim, never the person who made it",
            "a claim that sounds absurd: do not simply build on it",
            "Never ask what the student has seen, felt, met or gone through",
            "nothing about what the student went through",
            "Ask about the ground of one claim at most twice",
            "When they are not sure, change the scene so that what makes it hard to judge becomes clear",
        ]);
        assert!(!visible(&prompt("en")).contains("their own experience"));
    }

    /// 需求方 2026-12-29：學生自己露出矛盾時要先問。也不能反過來到處挑錯。
    #[test]
    fn a_slip_of_the_student_is_asked_about_once_and_without_blame() {
        assert_rules(&[
            "When you filled cannot_both_hold, tell no new story",
            "both in their own words",
            "not which of the two is right",
            "Ask about the same pair once",
            "A changed view is thinking in motion, not a mistake",
        ]);
    }

    /// G6.1 拿掉說明後，學生不知道為什麼要聽這個故事。
    #[test]
    fn every_story_comes_with_its_purpose() {
        assert_rules(&["it is why this story: the student's idea in their own words"]);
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

    /// 需求方 2026-12-29：總結要出現，但只出現一次。
    #[test]
    fn only_a_summary_counts_as_one() {
        let closed = |reply, kind| super::closed_before([(reply, kind)].into_iter(), "結束討論");
        assert!(closed("你一開始說可以。", Some("wrap_up")));
        assert!(closed("你一開始說可以。\n\n可以按「結束討論」。", None));
        assert!(
            !closed("我想再聽你說說看。", Some("reason")),
            "forgot to ask"
        );
        assert!(!closed("這裡只聊這個題目。", None), "off topic");
        assert!(!closed("你一開始說可以。\n\n那現在呢？", Some("wrap_up")));
    }

    #[test]
    fn earlier_cases_are_listed_with_the_answers() {
        assert_eq!(asked_before([]), None);
        assert_eq!(asked_before([("這是整理。", "好")]), None, "asked nothing");
        let long = "很".repeat(super::ANSWER_CHARS + 1);
        let note = asked_before([
            ("我想看看習慣。\n\n第一題？", "算"),
            ("整理一下，沒有問題。", "好"),
            ("第二題？", long.as_str()),
        ])
        .unwrap();
        let listed = note.lines().find(|line| line.starts_with('[')).unwrap();
        let listed: serde_json::Value = serde_json::from_str(listed).unwrap();
        assert_eq!(
            listed[0],
            serde_json::json!({"you":"我想看看習慣。 第一題？","student":"算"})
        );
        assert_eq!(listed.as_array().unwrap().len(), 2);
        assert!(listed[1]["student"].as_str().unwrap().ends_with("很…"));
    }

    #[test]
    fn only_the_latest_cases_are_listed() {
        let turns = vec![("題目？", "好"); super::ASKED_SHOWN + 2];
        let note = asked_before(turns).unwrap();
        let listed = note.lines().find(|line| line.starts_with('[')).unwrap();
        assert_eq!(listed.matches("題目？").count(), super::ASKED_SHOWN);
    }

    /// 需求方 2026-12-29 試 G6.8.2：同一句問了五次。
    #[test]
    fn a_question_asked_twice_in_the_same_words_is_used_up() {
        let note = asked_before([
            ("小宇看見她。\n\n他能確定嗎？", "好"),
            ("換個地方。\n\n那他呢？", "什麼意思"),
            ("我的意思是換一個人。他能確定嗎？", "不能"),
        ])
        .unwrap();
        assert!(
            note.contains("USED UP QUESTIONS (data): [\"他能確定嗎？\"]"),
            "{note}"
        );
        let once = asked_before([("他能確定嗎？", "好"), ("那她呢？", "好")]).unwrap();
        assert!(!once.contains("USED UP"));
    }

    /// 2026-12-29 試 G6.8.3：換成別的人名就連問四次。
    #[test]
    fn another_name_does_not_make_a_new_question() {
        let used_up = |a: &str, b: &str| {
            asked_before([(a, "好"), (b, "好")])
                .unwrap()
                .contains("USED UP")
        };
        assert!(used_up(
            "小婷能確定自己這次有進步嗎？",
            "他能確定自己現在有進步嗎？"
        ));
        assert!(used_up(
            "Can Mia be sure she improved this time?",
            "Can Tom be sure he improved this time?"
        ));
        assert!(!used_up("小婷該拿高分嗎？", "小婷該把分數讓給同學嗎？"));
        assert!(!used_up(
            "小婷能確定自己這次有進步嗎？",
            "為什麼老師說了就算數？"
        ));
    }

    /// 需求方 2026-12-29 試 G6.8.2：情境已經寫明在做夢，再問能不能確定不是做夢，學生看不懂。
    #[test]
    fn a_scene_does_not_give_its_own_answer() {
        assert_rules(&[
            "it stops at the moment when the person does not know yet",
            "could somebody answer yes and somebody else no",
            "If both come to the same, it does not count",
            "if the question could have been asked before they said it, it does not follow them",
        ]);
        let note = super::topic_reminder("題目", None, false);
        assert!(note.contains("it never says which it really is"));
    }

    #[test]
    fn the_wording_of_the_last_two_replies_is_shown() {
        let note = asked_before([
            ("第一則。\n\n一？", "好"),
            ("先看小婷。\n\n她可以嗎？", "可以"),
            ("整理一下。", "好"),
            ("那換小安。\n\n他呢？", "不行"),
        ])
        .unwrap();
        let shown = note
            .lines()
            .find_map(|line| line.strip_prefix("YOUR LAST WORDING (data): "))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(shown).unwrap(),
            serde_json::json!([
                {"began":"先看小婷。 她可以嗎？","asked":"她可以嗎？"},
                {"began":"那換小安。 他呢？","asked":"他呢？"},
            ])
        );
    }

    #[test]
    fn the_question_stands_alone_after_a_blank_line() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        assert!(rules.contains("Leave a blank line before the question"));
    }
}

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
const DIALOGUE_VERSION: &str = "G6.10.0";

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

/// 兩句問句相同的比例到這裡就算同一題：換人名或加「現在」還是同一題，換了要判斷的事就不是。
const SAME_QUESTION: f64 = 0.6;

/// 問到第幾次就不再問。同一個句型換一個條件比較好懂（組員 2026-12-29），所以可以連用幾次。
const USED_UP_AFTER: usize = 3;

/// 問過太多次的問句，只換人名或幾個字也算（列第一次的說法）。模型看得到整場對話，還是會一直問同一句。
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
        .filter(|(_, count)| *count >= USED_UP_AFTER)
        .map(|(question, _)| question)
        .collect()
}

/// 相鄰兩字的組合，不看標點與空白。
fn pairs(text: &str) -> Vec<(char, char)> {
    let chars: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// 兩句共有幾組相鄰兩字。
fn shared(a: &[(char, char)], b: &[(char, char)]) -> usize {
    let mut left = b.to_vec();
    a.iter()
        .filter(|pair| {
            let found = left.iter().position(|other| other == *pair);
            found.map(|i| left.swap_remove(i)).is_some()
        })
        .count()
}

/// 兩句共有的相鄰兩字占多少，0 到 1。
fn alike(a: &str, b: &str) -> f64 {
    let (a, b) = (pairs(a), pairs(b));
    match a.len() + b.len() {
        0 => 1.0,
        total => (2 * shared(&a, &b)) as f64 / total as f64,
    }
}

/// 學生的一句話至少幾組相鄰兩字才拿來比：「我不知道」說兩次不是在強調什麼。
const POINT_PAIRS: usize = 7;
/// 較短那一則有這麼多出現在另一則裡，就是又說了一次。
const SAME_POINT: f64 = 0.8;

/// 學生這一則又說了先前說過的話：回傳第一次的說法與總共說了幾次。
fn said_again<'a>(earlier: &[&'a str], latest: &str) -> Option<(&'a str, usize)> {
    let latest = pairs(latest);
    let same: Vec<&str> = earlier
        .iter()
        .copied()
        .filter(|text| {
            let text = pairs(text);
            let shorter = text.len().min(latest.len());
            shorter >= POINT_PAIRS && shared(&text, &latest) as f64 >= SAME_POINT * shorter as f64
        })
        .collect();
    Some((*same.first()?, same.len() + 1))
}

/// 放在整段提示的最後：問太多次的問題，和學生一再重複的話。放在中間時模型會跳過，
/// 實測同一題換人換場景問了八次，學生說「不重要」說到第三遍（2026-12-29）。
pub(crate) fn last_check<'a>(
    turns: impl IntoIterator<Item = (&'a str, &'a str)>,
    latest: &str,
) -> Option<String> {
    let turns: Vec<_> = turns.into_iter().collect();
    let mut notes = Vec::new();
    let repeated = repeated_questions(turns.iter().map(|(reply, _)| *reply));
    if !repeated.is_empty() {
        notes.push(format!(
            "USED UP QUESTIONS (data): {}\nYou asked each of these three times or more, with at most the name or a few words changed. This reply must not ask them, nor anything whose answer would come to the same, whatever the story is and even if the topic is about exactly that: the student's answer to them is known. A new story that ends in the same question is the same question. The one exception is your last question when the student asks for a summary without answering it. Ask what follows from their answer, or about another part of what they said.",
            serde_json::json!(repeated)
        ));
    }
    let mut answers: Vec<&str> = turns.iter().map(|(_, answer)| *answer).collect();
    if answers
        .last()
        .is_some_and(|last| last.trim() == latest.trim())
    {
        answers.pop();
    }
    if let Some((point, times)) = said_again(&answers, latest) {
        notes.push(format!(
            "SAID AGAIN (data): {}\nThe student has now said this {times} times. It is their main point, and you have been passing over it. Take it as said: do not ask for its reason again and do not lead back to the question they have left behind. Stay with this point: show one person in a small scene where living by it costs something else that matters, and ask which of the two should give way.",
            serde_json::json!(one_line(point, ANSWER_CHARS))
        ));
    }
    (!notes.is_empty()).then(|| format!("CHECK THIS LAST\n{}", notes.join("\n")))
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
             - When the student gave the same reason more than once, or told you what their point is, that reason is settled for every case where it plainly holds. If it is a claim about how things are, test that claim once by showing someone who has to tell whether it is so. After that, test it with a case where it is hard to say whether it holds, or turn to what the opening question asks and they have not discussed yet.\n\
             {}",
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
        exploration_socratic::{asked_before, dialogue_system, last_check},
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
            "changed it twice",
            "do not retell it: say only what is different now",
            "say in a few words that you are turning to another side",
        ]);
    }

    /// 需求方 2026-12-29：學生說「不可能」，AI 卻一直換時鐘，沒問過他怎麼知道。
    #[test]
    fn a_claim_that_no_story_can_test_is_asked_about_its_ground() {
        assert_rules(&[
            "they call your case impossible",
            "answer with that claim instead of what you asked",
            "how that person could tell whether it is so",
            "put the two steps side by side",
            "do not apologize for it, say that they are right or swap its details",
            "If they only repeat it, leave it standing",
            "For a ground question take up their claim in their own words",
        ]);
    }

    /// 需求方 2026-12-29：「我有破綻不抓，不爽」。也不能反過來到處挑錯。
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

    /// 需求方 2026-12-29 試 G6.8.2：同一句問了五次。
    #[test]
    fn a_question_asked_three_times_is_used_up() {
        let note = last_check(
            [
                ("小宇看見她。\n\n他能確定嗎？", "好"),
                ("換個地方。\n\n那他呢？", "什麼意思"),
                ("我的意思是換一個人。他能確定嗎？", "不能"),
                ("再換一個人。他能確定嗎？", "不能"),
            ],
            "不能",
        )
        .unwrap();
        assert!(
            note.contains("USED UP QUESTIONS (data): [\"他能確定嗎？\"]"),
            "{note}"
        );
        let twice = [("他能確定嗎？", "好"), ("他能確定嗎？", "好")];
        assert_eq!(last_check(twice, "好"), None);
    }

    /// 2026-12-29 試 G6.8.3：換成別的人名就連問四次。
    #[test]
    fn another_name_does_not_make_a_new_question() {
        let used_up =
            |a: &str, b: &str| last_check([(a, "好"), (b, "好"), (b, "好")], "好").is_some();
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

    /// 需求方 2026-12-29 試 G6.9.2：同一句話說到第三遍，AI 還是繞回原來的問題。
    #[test]
    fn a_point_the_student_repeats_is_taken_up() {
        let point = "努力過就好，分數高不高其實沒關係";
        let turns = [
            ("她該拿高分嗎？", "不用。努力過就好，分數高不高其實沒關係"),
            ("換個人。他呢？", "我不知道"),
            ("那這次呢？", point),
        ];
        let note = last_check(turns, point).unwrap();
        assert!(
            note.contains("SAID AGAIN (data): \"不用。努力過就好"),
            "{note}"
        );
        assert!(note.contains("said this 2 times"));
        assert_eq!(
            last_check(turns, "我不知道"),
            None,
            "too short to be a point"
        );
        assert_eq!(last_check(turns, "可是老師會看分數決定誰能上台"), None);
    }

    /// 組員 2026-12-29：「句式重複其實比較好理解」，需求方同意。
    #[test]
    fn the_same_way_of_asking_may_come_back() {
        assert_rules(&["The same way of putting the question is fine while one fact changes"]);
    }

    /// 組員 2026-12-29：「感覺現在有點像在做邊界條件測試」，希望談到價值衝突與權衡；需求方同意。
    #[test]
    fn a_clear_view_is_followed_by_what_lies_behind_it() {
        assert_rules(&[
            "While their answers are short, unsure or without a reason, go on with such changes",
            "Once they have a clear view and a reason",
            "neither side is the right one",
        ]);
    }

    /// 組員 2026-12-29：「它一直關心是什麼經驗讓我有這種想法」；需求方：「有點像在挖隱私」。
    #[test]
    fn the_students_life_is_not_asked_about() {
        assert_rules(&[
            "tests the claim, never the person who made it",
            "Never ask what the student has seen, felt or gone through",
        ]);
        assert!(!visible(&prompt("en")).contains("their own experience"));
        assert_rules(&["ask for its reason in plain words"]);
    }

    /// 需求方 2026-12-29：「詢問理由是必要的」。同一個說法不問第二次。
    #[test]
    fn a_reason_is_asked_for_once_per_view() {
        assert_rules(&[
            "Ask for the reason of one claim once",
            "whenever the student says something new without a reason, you may ask for it once",
            "take it as their view and tell a story in which it makes a difference",
        ]);
    }

    /// 需求方 2026-12-29 試 G6.8.2：情境寫明在做夢，再問能不能確定不是做夢。
    #[test]
    fn a_story_does_not_give_its_own_answer() {
        assert_rules(&["the story must not already say that it is or is not"]);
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

    #[test]
    fn the_question_stands_alone_after_a_blank_line() {
        let prompt = prompt("zh-TW");
        let rules = visible(&prompt);
        assert!(rules.contains("Leave a blank line before the question"));
    }
}

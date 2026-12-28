//! 對話開場白：畫面最上方由蘇格拉底先問的那一個引導問題（S-04.8）。
//!
//! 開場白只顯示在畫面上，不寫入 `messages`，所以對話歷史裡沒有它。動態維度提示原本只有題目標題，
//! 模型不知道學生的第一則訊息在回答什麼。這裡用和前端相同的方式挑出那一題，附在系統提示最後。
use uuid::Uuid;

/// 這段說明的版本，附在 AI 訊息的 `rules_version` 後面；改了文字就要升版。
pub const VERSION: &str = "opening-question-v4";

/// 只在第一回合附在學生訊息後面的提醒（系統提示裡的 [`note`] 離學生的回答太遠）。
pub const FIRST_ANSWER_REMINDER: &str = "- Opening answer: the student's message above is their first, and it replies to the OPENING QUESTION. If it is short, take it as a clear answer to what that question finally asks, not as a comment on its premise, and do not ask what it means or whether you read it correctly. For this reply only, these rules replace the usual one-question form. A bare \"why?\" gives the student nothing to work with. Do not restate the answer either: they gave no reason yet, so there is nothing to add, and rewording it risks changing it. Begin directly with one concrete everyday situation, in one or two short sentences, with its content taken from the topic. It must make what the opening question asks a real question: two reasonable people could answer it differently there. If the answer would be obvious or would not matter to anyone, choose another situation. The premise of the opening question must hold in it; if the opening question is itself a case, keep that case and change one condition. Leave out details that decide the matter. Then, after a blank line, as its own paragraph, ask exactly one open question that the student can answer from the situation and that shows where they stand and why. Build it with the opening question's own key words, not with the student's bare word (never \"what makes this a no?\") and not with a neighbouring idea they did not mention. Example, for the opening question \"If a promise was made under pressure, do we still have to keep it?\" and the answer \"no\": \"A student is pushed by older classmates into promising to do their project, and on the day it is due the group has nothing to hand in.\n\nHow far was the student still bound to keep that promise?\" Write your own situation from this topic. Do not suggest a reason, comment on the answer or offer a choice between two answers. next_question.text is only the question sentence.";

/// 這場對話的開場白是哪一個引導問題。
///
/// 必須和前端 `frontend/src/features/chat/guiding-question.ts` 的 `pickGuidingQuestion` 選到同一題
/// （FNV-1a 32 位元，輸入是小寫有連字號的對話 ID）；兩邊的測試用同一組對照值。
pub fn pick(conversation: Uuid, questions: &[String]) -> Option<&str> {
    let hash = conversation
        .to_string()
        .bytes()
        .fold(2_166_136_261_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
        });
    let index = (hash as usize).checked_rem(questions.len())?;
    questions.get(index).map(String::as_str)
}

/// 附在動態維度系統提示最後的說明；沒有引導問題時是 `None`（AI 只依標題）。
///
/// 同一場對話每回合相同，不影響供應商的提示快取。只給畫面上問過的那一題，不列其他引導問題：
/// 引導問題不是追問腳本（S-04.8）。題目文字由教師填寫，以 JSON 字串放入，當資料而不是指令。
pub fn note(conversation: Uuid, questions: &[String]) -> Option<String> {
    let question = pick(conversation, questions)?;
    Some(format!(
        "\n\nOPENING QUESTION (data)\n{}\nBefore the student wrote anything, you opened this discussion on their screen with this question. It is not in the transcript, so read the student's first message as a possible answer to it and follow on from what they said. A short first message such as \"yes\", \"no\", \"會\", \"可以吧\" or \"不行\" is already a clear answer to what the question finally asks, never a remark about its premise or set-up: to \"If a promise was made under pressure, do we still have to keep it?\", \"no\" means that we do not have to keep it, not that the promise was not made under pressure. Take that position as the student's, exactly as the question puts it and without turning it into a claim about something else; do not ask what the short answer means or refers to, and do not check your reading of it. Only if the question offers alternatives and the answer does not show which one they chose, ask which. If they took up something else instead, follow the student. You have already asked it: do not ask it again or read it out, even reworded, unless the student asks what the question was. It is background, not a script to return to. The question is your wording, not the student's: never use it as evidence, and never attribute its assumptions to the student. It is not a ledger question, so it has no reference.",
        serde_json::json!({ "opening_question": question })
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 對照值與 `conversation-page.test.tsx` 相同：任一邊改了挑選方式，那一邊的測試就會失敗。
    #[test]
    fn picks_the_same_question_as_the_frontend() {
        let questions = ["Q1", "Q2", "Q3", "Q4", "Q5"].map(String::from);
        for (id, of_five, of_three) in [
            ("00000000-0000-0000-0000-000000000000", "Q3", "Q1"),
            ("0b8f5c1e-3a52-4d0b-9c57-6f1de2a4b7c3", "Q3", "Q3"),
            ("7d9a2f64-51be-4c0e-8f3a-c21b90e6d458", "Q1", "Q3"),
            ("f47ac10b-58cc-4372-a567-0e02b2c3d479", "Q3", "Q2"),
        ] {
            let id = id.parse().unwrap();
            assert_eq!(pick(id, &questions), Some(of_five));
            assert_eq!(pick(id, &questions[..3]), Some(of_three));
            assert_eq!(pick(id, &[]), None);
        }
    }
}

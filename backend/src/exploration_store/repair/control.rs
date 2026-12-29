//! R3.9.2. Only an explicit, whole-message command gets a local response.
//! The model chooses the dialogue move on every other managed turn.
use crate::exploration_socratic::prompts::{File, Prompts};
pub(crate) const UNSCORED: &str = "r35_control_unscored";
const STOP: &str = "R392_DIRECT_STOP";
const AI_STOP: &str = "R392_AI_STOP";
/// 學生可能在說自己的安危：這一回合不記帳、不評分。代碼不寫原因，稽核資料裡看不出是哪位學生的事。
pub(crate) const SET_ASIDE: &str = "R392_SET_ASIDE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Continue, // original, unmanaged route
    Model,
    Stop,
}

impl Decision {
    pub(crate) fn reply(self, language: &str) -> Option<&'static str> {
        if self != Self::Stop {
            return None;
        }
        Some(match language {
            "en" => "Thank you for the discussion. You can press the End discussion button.",
            "es" => "Gracias por la conversación. Puedes pulsar «Terminar discusión».",
            _ => "好的，謝謝你參與討論。可以按「結束討論」按鈕。",
        })
    }
    pub(crate) fn audit(
        self,
        engagement: Option<&str>,
        wrap: Option<&str>,
        wrap_up: bool,
        question: bool,
    ) -> Option<&'static str> {
        match self {
            Self::Continue => None,
            Self::Stop => Some(STOP),
            Self::Model => Some(match (engagement, wrap, wrap_up, question) {
                (Some("end"), _, _, false) => AI_STOP,
                (Some("end"), _, _, true) => "R392_STOP_WITH_QUESTION",
                (_, Some("confirmation"), _, true) => "R392_AI_CONFIRM",
                (_, _, true, false) => "R392_AI_OFFER",
                (_, _, _, true) => "R392_AI_QUESTION",
                _ => "R392_OTHER",
            }),
        }
    }
}

pub(crate) fn reserved(reason: &str) -> bool {
    reason.starts_with("R392_")
        || reason.starts_with("R391_")
        || reason.starts_with("R39_")
        || reason.starts_with("R38_")
        || reason.starts_with("R37_")
        || reason.starts_with("R36_")
        || reason.starts_with("R35_")
}
pub(crate) fn unscored(reason: &str) -> bool {
    matches!(
        reason,
        STOP | AI_STOP
            | SET_ASIDE
            | "R391_DIRECT_STOP"
            | "R391_AI_STOP"
            | "R39_DIRECT_STOP"
            | "R39_AI_STOP"
            | "R38_DIRECT_STOP"
            | "R38_AI_STOP"
            | "R37_DIRECT_STOP"
            | "R37_AI_STOP"
            | "R36_DIRECT_STOP"
            | "R36_AI_STOP"
            | "R35_STOP_REQUEST"
            | "R35_REPEAT_OFFER"
    )
}

/// 學生說要結束的同一句裡還有回答：照樣記帳。結束鈕與不再提問照舊，只有帳本把這回合當成回答。
pub(crate) fn answer_before_stopping(
    reason: Option<&str>,
    exploration: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let recorded = exploration.filter(|e| {
        reason == Some(AI_STOP)
            && e["events"]
                .as_array()
                .is_some_and(|events| !events.is_empty())
    })?;
    let mut recorded = recorded.clone();
    recorded["engagement"] = "answer".into();
    Some(recorded)
}

pub(crate) fn decide<'a>(turns: impl IntoIterator<Item = (&'a str, &'a str)>) -> Decision {
    let Some(("student", text)) = turns.into_iter().last() else {
        return Decision::Model;
    };
    let command = text
        .trim()
        .trim_end_matches(['。', '！', '!', '.'])
        .trim()
        .to_lowercase();
    match command.as_str() {
        "請結束這次討論"
        | "我要結束這次討論"
        | "請結束討論"
        | "please end this discussion"
        | "por favor, termina esta discusión" => Decision::Stop,
        _ => Decision::Model,
    }
}

fn button(language: &str) -> &'static str {
    match language {
        "en" => "End discussion",
        "es" => "Terminar discusión",
        _ => "「結束討論」",
    }
}

/// 結束鈕上的字，不含中文引號：回覆裡提到按鈕時不一定加引號。
pub(crate) fn button_label(language: &str) -> &'static str {
    button(language).trim_matches(['「', '」'])
}

/// 收尾的回覆後面空一行固定接這一句（需求方 2026-12-29）。模型自己寫時把意思寫反過：「想繼續的話，
/// 可以按『結束討論』」。學生中途要的摘要不接：那不是收尾，要接著問下去（需求方 2026-12-29：
/// 「摘要直接觸發結束很不好」）。沒有回覆文字、回覆裡還有問題，或已經提到按鈕時也不接。
pub(crate) fn how_to_end(language: &str, reply: &str) -> Option<String> {
    let button = button(language);
    if reply.trim().is_empty()
        || reply.contains(['?', '？'])
        || reply.contains(button_label(language))
    {
        return None;
    }
    Some(match language {
        "en" => format!(
            "If you want to end here, press {button}. If you want to go on, just keep writing."
        ),
        "es" => format!(
            "Si quieres terminar aquí, pulsa {button}. Si quieres seguir, solo tienes que escribir."
        ),
        _ => format!("想結束的話，可以按{button}；想繼續的話，直接接著聊就好。"),
    })
}

/// 每回合的指示（`prompts/turn.txt`），模型回覆前最後讀到的規則。`open_point` 含學生原句，最後才填。
pub(crate) fn instruction(
    prompts: &Prompts,
    language: &str,
    shown: &[&str],
    open_point: &str,
) -> String {
    let button = button(language);
    prompts.render(
        File::Turn,
        shown,
        &[("button", button), ("open_point", open_point)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_to_end_follows_a_conclusion_only() {
        for language in ["zh-TW", "en", "es"] {
            let line = how_to_end(language, "你一開始說可以。").unwrap();
            assert!(line.contains(button(language)), "{line}");
            assert_eq!(how_to_end(language, &line), None, "never twice");
            assert_eq!(how_to_end(language, "那小安呢？"), None);
            assert_eq!(
                how_to_end(language, ""),
                None,
                "answered by the server later"
            );
        }
    }

    #[test]
    fn only_deliberate_commands_skip_model() {
        assert_eq!(decide([("student", "請結束討論！")]), Decision::Stop);
        for text in [
            "不會，關我屁事",
            "不檢舉",
            "不想管",
            "我想結束了",
            "戰爭應該結束嗎？",
            "「請結束討論」",
            "我還不想結束討論",
            "假如你說：請結束討論",
            "我不想回答這題",
            "我說過了",
            "差不多要結束了吧",
            "到此為止",
            "我要結束了！",
            "今天聊到這就好",
        ] {
            assert_eq!(decide([("student", text)]), Decision::Model, "{text}");
        }
    }
    /// 盲評 2026-12-28：「講過了」被當成要結束，「你會寫python嗎」則順著聊下去；系統提示裡有規則也沒用，
    /// 所以寫在模型最後讀到的這一段。
    #[test]
    fn a_closed_question_or_an_off_topic_request_returns_to_the_topic() {
        for language in ["zh-TW", "en", "es"] {
            let note = instruction(&Prompts::built_in(), language, &[], "");
            for rule in [
                "that closes the question, never the discussion",
                "use a new story to ask about a side of the topic not discussed yet",
                "without another story. Go back to their own idea",
                "only repeat a word of yours with a question mark",
                "ask about the ground of that claim, by the rules above, not another version of the case",
                "do not do it, offer it, ask about it or let them choose",
                "ask your last unanswered question again",
                "Except when ending, caring for their safety or when they want no question, always finish with one",
            ] {
                assert!(note.contains(rule), "{language}: misses {rule:?}");
            }
        }
    }
    /// 換方向的提示是看前幾回合算的，還不知道學生這一則說了新的東西。
    #[test]
    fn a_new_thought_is_not_left_because_earlier_turns_went_in_circles() {
        let note = instruction(&Prompts::built_in(), "zh-TW", &["circling"], "");
        assert!(note.contains("ignore this and stay with it"));
        let new = note.find("They bring something of their own").unwrap();
        assert!(note.find("You filled cannot_both_hold").unwrap() < new);
        assert!(new < note.find("They reject your case as impossible").unwrap());
    }

    #[test]
    fn cases_that_showed_something_are_compared_before_another_is_told() {
        let note = instruction(&Prompts::built_in(), "zh-TW", &[], "");
        let compare = note
            .find("judged three versions of the same story")
            .unwrap();
        assert!(note.find("You filled cannot_both_hold").unwrap() < compare);
        assert!(compare < note.find("Otherwise: a judgment about the case").unwrap());
    }

    /// 分數到門檻的那一則，學生說的話正好和自己先前的理由衝突，卻被收尾蓋過去。
    #[test]
    fn a_clash_with_their_own_words_comes_before_the_closing() {
        let note = instruction(&Prompts::built_in(), "zh-TW", &["closing"], "");
        let check = note
            .find("If you filled cannot_both_hold, do not close")
            .unwrap();
        assert!(check < note.find("OTHERWISE CLOSE NOW").unwrap());
        assert!(note.contains("before a new story, a question about the ground and closing"));
    }

    /// 2026-12-29 用 Luna 實測：玩笑話被當成真的有危險，直接給電話，回答也沒記到。
    #[test]
    fn an_exaggeration_goes_on_with_the_discussion_unless_they_may_mean_it() {
        let note = instruction(&Prompts::built_in(), "zh-TW", &[], "");
        for rule in [
            "Joking exaggeration about an ordinary annoyance",
            "treat the rest as an ordinary answer and go on",
            "If anything suggests that they mean it, follow the line above instead",
        ] {
            assert!(note.contains(rule), "misses {rule:?}");
        }
    }
    #[test]
    fn model_decisions_are_distinct() {
        let m = Decision::Model;
        assert_eq!(m.audit(Some("end"), None, false, false), Some(AI_STOP));
        assert_eq!(
            m.audit(Some("end"), None, true, true),
            Some("R392_STOP_WITH_QUESTION")
        );
        assert_eq!(
            m.audit(Some("answer"), Some("closing"), true, false),
            Some("R392_AI_OFFER")
        );
        assert_eq!(
            m.audit(None, Some("confirmation"), false, true),
            Some("R392_AI_CONFIRM")
        );
        assert!(!unscored("R392_AI_OFFER"));
        assert!(unscored("R35_REPEAT_OFFER"));
        assert!(unscored("R37_AI_STOP"));
        assert!(reserved("R37_AI_OFFER"));
        assert!(reserved("R38_AI_QUESTION"));
        assert!(reserved("R391_AI_QUESTION"));
        assert!(unscored("R391_AI_STOP"));
        assert!(unscored("R391_DIRECT_STOP"));
        assert!(reserved("R39_AI_QUESTION"));
        assert!(unscored("R39_AI_STOP"));
        assert!(unscored("R39_DIRECT_STOP"));
        assert!(unscored("R38_AI_STOP"));
        assert!(unscored("R38_DIRECT_STOP"));
    }
    #[test]
    fn score_does_not_force_a_question() {
        for shown in [&["ready", "circling"][..], &["circling"]] {
            let note = instruction(&Prompts::built_in(), "zh-TW", shown, "");
            assert!(note.contains("at any score") && note.contains("結束討論"));
            assert!(!note.contains("exactly one question"));
            assert_eq!(note.matches("結束討論").count(), 1);
            assert!(note.contains("go deeper immediately"));
            assert!(note.contains("Tone alone never signals an exit"));
            assert!(note.contains("even alongside an answer"));
            assert!(note.contains("They ask for a summary, also when the same message answers"));
            assert!(note.contains("Asking for a summary is not a wish to end"));
            assert!(note.contains("after a blank line ask one short question"));
            assert!(note.contains("leave the repeated issue"));
        }
    }
}

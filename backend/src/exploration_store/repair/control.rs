//! R3.9.2. Only an explicit, whole-message command gets a local response.
//! The model chooses the dialogue move on every other managed turn.
pub(crate) const UNSCORED: &str = "r35_control_unscored";
const STOP: &str = "R392_DIRECT_STOP";
const AI_STOP: &str = "R392_AI_STOP";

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

pub(crate) fn instruction(language: &str, ready: bool, circling: bool) -> String {
    let button = match language {
        "en" => "End discussion",
        "es" => "Terminar discusión",
        _ => "「結束討論」",
    };
    let mut note = format!(
        r#"THIS TURN (R3.9.2)
Read the student's latest message in context, even after a prior stop, and follow the first line that fits.
- They clearly ask to end the whole conversation (such as "I want to stop"), even alongside an answer: acknowledge briefly and point once to the {button} button. No question, feedback request or final check (engagement end, question_type wrap_up, wrapup_intent closing, next_question null). Ignore quoted, negated or hypothetical exits. Confirm only a genuinely unclear exit cue.
- They only ask for a summary: summarize now, even after stopping (engagement answer, question_type wrap_up, wrapup_intent closing, next_question null). No new question or exit reminder.
- They say they already answered, complain about repetition, or refuse a question without giving a judgment: that closes the question, never the discussion. Do not mention ending. Say in a word or two that you are moving on, then use a new story to ask about a side of the topic not discussed yet.
- They ask for something outside the topic (code, homework, other subjects, you): do not do it, offer it, ask about it or let them choose. Never say that you can. Say in one short sentence that you only talk about this topic here, then ask your last unanswered question again, in the same reply.
- They say your question has nothing to do with the topic: agree in a few words, without another story. Go back to their own idea about the topic and ask one plain question about it.
- They seem lost, or only repeat a word of yours with a question mark: your wording was unclear. Do not ask what they mean. Say in one sentence what you wanted to find out, then ask again more simply.
- Otherwise: a judgment about the case is an answer, even if blunt or one word. Tone alone never signals an exit.
Except when ending or summarizing, always finish with one useful, answerable question about the topic. If they want to continue, go deeper immediately. A clear position alone does not end discussion. Close naturally at any score only after exploring central reasons and meaningful alternatives with no useful issue left. Summarize briefly using the summary rules above."#
    );
    if ready {
        note.push_str("\nThe score is advisory. A request to continue takes priority.");
    }
    if circling {
        note.push_str(
            "\nLeave the repeated issue. Explore a different unresolved reason or tradeoff.",
        );
    }
    note
}

#[cfg(test)]
mod tests {
    use super::*;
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
            let note = instruction(language, false, false);
            for rule in [
                "that closes the question, never the discussion",
                "use a new story to ask about a side of the topic not discussed yet",
                "without another story. Go back to their own idea",
                "only repeat a word of yours with a question mark",
                "do not do it, offer it, ask about it or let them choose",
                "ask your last unanswered question again",
                "Except when ending or summarizing, always finish with one",
            ] {
                assert!(note.contains(rule), "{language}: misses {rule:?}");
            }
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
        for ready in [true, false] {
            let note = instruction("zh-TW", ready, true);
            assert!(note.contains("at any score") && note.contains("結束討論"));
            assert!(!note.contains("exactly one question"));
            assert_eq!(note.matches("結束討論").count(), 1);
            assert!(note.contains("go deeper immediately"));
            assert!(note.contains("Tone alone never signals an exit"));
            assert!(note.contains("even alongside an answer"));
            assert!(note.contains("They only ask for a summary"));
            assert!(note.contains("Leave the repeated issue"));
        }
    }
}
